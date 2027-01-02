# programs.apklander. `packages` are this flake's own, so that everything fits together.
{ packages }:
{
  config,
  lib,
  pkgs,
  ...
}:
let
  inherit (lib)
    mkEnableOption
    mkIf
    mkMerge
    mkOption
    types
    ;
  cfg = config.programs.apklander;
  waydroid = config.virtualisation.waydroid.package;

  setup = lib.getExe cfg.package.setup;
  install = lib.escapeShellArgs (
    [
      setup
      "install"
    ]
    ++ lib.optionals (cfg.armTranslator != null) [
      "--arm-translator"
      (pkgs.callPackage ./arm-translator.nix { } + "/prebuilts")
    ]
  );

  # A setting that is left out can be changed in the panel.
  setting =
    type: description:
    mkOption {
      type = types.nullOr type;
      default = null;
      inherit description;
    };
  minutes = types.either (types.enum [ "never" ]) (types.ints.between 0 10080);
  removeUnset = lib.converge (lib.filterAttrsRecursive (_: value: value != null && value != { }));
in
{
  options.programs.apklander = {
    enable = mkEnableOption "APKLander, which shows Android apps as normal windows. It turns on Waydroid as well";

    package = mkOption {
      type = types.package;
      default = packages.${pkgs.stdenv.hostPlatform.system}.apklander;
      defaultText = lib.literalMD "`apklander` from this flake";
      description = "The APKLander package to use.";
    };

    autoStart = mkOption {
      type = types.bool;
      default = true;
      description = ''
        Whether to start Android when you log in, so that apps open quickly. It needs about 1 GB of memory.

        Otherwise Android starts when you open the first app or the settings panel, which then takes a while longer.
      '';
    };

    settingsPanel = mkOption {
      type = types.bool;
      default = true;
      description = "Whether to install the settings panel.";
    };

    armTranslator = mkOption {
      type = types.nullOr (types.enum [ "libndk" ]);
      default = "libndk";
      description = ''
        What runs apps that were only made for ARM, which is most games and many others. `null` does without them.

        libndk belongs to Google and isn't free software, so `nixpkgs.config` has to allow that, for example with
        `allowUnfree = true`.
      '';
    };

    downloadAndroid = mkOption {
      type = types.bool;
      default = true;
      description = ''
        Whether to download Android if Waydroid doesn't have it yet. That's 1 GB, or 1.4 GB with Google Play. Otherwise
        the settings panel and `apklander download` can do that once.
      '';
    };

    googlePlay = mkOption {
      type = types.bool;
      default = false;
      description = ''
        Whether to download the version of Android with Google's own Play Store and services. This only matters for the
        first download. Later, the settings panel changes it on its page "App stores".
      '';
    };

    waydroid = mkOption {
      type = types.enum [
        "apklander"
        "original"
      ];
      default = "apklander";
      description = ''
        Which Android to download. That of APKLander's version of Waydroid has fixes for sound, videos and apps that
        crash, and the original doesn't. This only matters for the first download. Later, the settings panel changes it
        on its page "Waydroid".
      '';
    };

    settings = mkOption {
      default = { };
      description = ''
        Settings for all users. Those that are set here can't be changed in the settings panel, all others can.
      '';
      example = lib.literalExpression ''
        {
          appearance.dark_mode = "on";
          devices.location = false;
          performance.cores = 4;
          apps."org.videolan.vlc".internet = false;
        }
      '';
      type = types.submodule {
        options = {
          appearance = {
            dark_mode = setting (types.enum [
              "desktop"
              "on"
              "off"
            ]) "Whether apps are dark. `desktop` follows the desktop.";
            text_size = setting (types.numbers.between 0.8 2) "Size of text in apps, where 1 is normal.";
            timezone = setting types.str "Time zone of apps, like `Europe/Berlin`. `host` is this computer's.";
            icon_badge = setting types.bool "Whether to mark the icons of Android apps.";
            system_apps = setting types.bool "Whether the apps that came with Android are in the desktop's app menu.";
          };
          input.right_click = setting (types.enum [
            "hold"
            "mouse"
          ]) "Whether apps get a right click as a finger that is held down, or as a mouse button.";
          devices = {
            microphone = setting types.bool "Whether apps can use the microphone.";
            camera = setting types.bool "Whether apps can use the camera.";
            location = setting types.bool "Whether apps can ask for the location.";
          };
          sharing.clipboard = setting (types.enum [
            "both"
            "to_apps"
            "from_apps"
            "off"
          ]) "Which way copied text is shared between the desktop and apps.";
          sharing.notifications = setting types.bool "Whether the desktop shows the notifications of apps.";
          network.internet = setting types.bool "Whether apps can use the network.";
          performance.cores = setting (types.either (types.enum [ "all" ]) types.ints.positive) ''
            How many CPU cores Android may use, or `all`.
          '';
          performance.video =
            setting
              (types.enum [
                "1080p"
                "1440p"
                "2160p"
              ])
              ''
                The highest quality of VP9 videos in apps. With the original Waydroid, YouTube's own app stops at 1080p
                either way. More than `1080p` takes more of the processor, unless the graphics chip decodes them. Apps notice a change the next time Android
                starts.
              '';
          performance.video_on_chip = setting types.bool ''
            Whether the graphics chip decodes VP9 videos, if it can. This needs APKLander's version of Waydroid. Apps notice
            a change the next time Android starts.
          '';
          performance.save_memory =
            setting
              (types.enum [
                "off"
                "light"
                "moderate"
                "heavy"
              ])
              ''
                How much memory to take back from Android while it's awake. `light` forgets files that weren't used for
                some time, `moderate` also moves closed apps to swap, and `heavy` ends closed apps and moves unused parts
                of Android to swap. Ended apps may get no messages until they are opened again.
              '';
          hibernation = {
            sleep_after = setting minutes ''
              After how many minutes without an app Android sleeps, where 0 is right away. With `never`, it stays awake,
              so that messages arrive at any time.
            '';
            sleep_on_battery = setting types.bool ''
              Whether Android sleeps as soon as no app is open while the computer runs on its battery, whatever
              `sleep_after` says.
            '';
            after = setting minutes ''
              After how many minutes of sleep Android's memory moves to swap, or `never`.
            '';
            stop_after = setting minutes ''
              After how many minutes of sleep Android stops, or `never`. The next app starts it again.
            '';
          };
          apps = mkOption {
            default = { };
            description = "Settings of single apps, by package name.";
            type = types.attrsOf (
              types.submodule {
                options = {
                  internet = setting types.bool "Whether this app can use the network.";
                  notifications = setting types.bool "Whether this app can send notifications.";
                  enabled = setting types.bool ''
                    Whether this app can run at all. Also works for most apps that came with Android, like
                    `com.google.android.projection.gearhead`, which is Android Auto.
                  '';
                };
              }
            );
          };
        };
      };
    };
  };

  config = mkMerge [
    (mkIf cfg.enable {
      virtualisation.waydroid = {
        enable = true;
        # The other one needs iptables' old tables, which recent kernels don't have.
        package = lib.mkDefault pkgs.waydroid-nftables;
      };

      environment.systemPackages = [
        cfg.package
        cfg.package.setup
      ]
      ++ lib.optional cfg.settingsPanel cfg.package.panel;
      services.dbus.packages = [ cfg.package ];
      # Waydroid has an installer of its own, which would open app files otherwise.
      xdg.mime.defaultApplications = mkIf cfg.settingsPanel (
        lib.genAttrs [
          "application/vnd.android.package-archive"
          "application/x-android-app-bundle"
        ] (_: lib.mkDefault "io.github.drazere.APKLander.desktop")
      );
      security.polkit.enable = true;
      systemd.packages = [
        cfg.package
        cfg.package.setup
      ];

      environment.etc."apklander/config.toml".source = (pkgs.formats.toml { }).generate "apklander.toml" (
        removeUnset cfg.settings
      );

      # Changes to the files in Android restart Waydroid's service, and with it Android.
      systemd.services.waydroid-container = {
        path = [ waydroid ];
        preStart = install;
        # Waydroid stops Android itself. If the commands it runs for that got the signal too, it would sometimes take
        # Android for stopped and leave it running.
        serviceConfig.KillMode = "mixed";
      };
      # The settings app starts this after downloading Android.
      systemd.services.apklander-setup = {
        overrideStrategy = "asDropin";
        path = [ waydroid ];
        serviceConfig.ExecStart = [
          ""
          install
        ];
      };

      systemd.services."apklander-download@" = {
        overrideStrategy = "asDropin";
        path = [ waydroid ];
      };

      systemd.services.apklander-download = mkIf cfg.downloadAndroid {
        description = "Download Android for Waydroid";
        wantedBy = [ "multi-user.target" ];
        wants = [ "network-online.target" ];
        after = [
          "network-online.target"
          "waydroid-container.service"
        ];
        unitConfig.ConditionPathExists = "!/var/lib/waydroid/waydroid_base.prop";
        path = [ waydroid ];
        script = ''
          ${setup} download ${cfg.waydroid}-${if cfg.googlePlay then "gapps" else "vanilla"}
          ${install}
        '';
        serviceConfig = {
          Restart = "on-failure";
          RestartSec = 60;
        };
      };

      systemd.user.services.apklander = {
        # Menu entries find the program through the PATH, so that they survive updates.
        path = [
          cfg.package
          waydroid
        ];
        wantedBy = mkIf cfg.autoStart [ "graphical-session.target" ];
      };
    })

    # Turning this off also removes the files from Android.
    (mkIf (!cfg.enable && config.virtualisation.waydroid.enable) {
      systemd.services.waydroid-container = {
        path = [ waydroid ];
        preStart = "${lib.getExe packages.${pkgs.stdenv.hostPlatform.system}.apklander.setup} remove";
      };
    })
  ];
}
