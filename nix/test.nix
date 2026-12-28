# Starts Android in a virtual machine with a desktop, using the NixOS module. Apps open there too, but the
# virtual machine has no GPU, so their pictures can't be tested.
{
  lib,
  testers,
  fetchurl,
  runCommand,
  unzip,
  module,
}:
let
  # The images "waydroid init" would download.
  android =
    let
      mirror = "https://downloads.sourceforge.net/project/waydroid/images";
      system = fetchurl {
        url = "${mirror}/system/lineage/waydroid_x86_64/lineage-20.0-20260927-VANILLA-waydroid_x86_64-system.zip";
        hash = "sha256-BTVSclv0riXi0/fm8ZRyAylKqdc9wX/h86vmRuXTvYo=";
      };
      vendor = fetchurl {
        url = "${mirror}/vendor/waydroid_x86_64/lineage-20.0-20261022-MAINLINE-waydroid_x86_64-vendor.zip";
        hash = "sha256-kWY8M3ATFFIItsUz1+H6KpFamGTdyPxWlm9AzXWWSKw=";
      };
    in
    runCommand "waydroid-images" { nativeBuildInputs = [ unzip ]; } ''
      mkdir $out
      unzip ${system} -d $out & unzip ${vendor} -d $out
      wait
    '';
in
testers.runNixOSTest {
  name = "apklander";
  node.pkgsReadOnly = false; # To allow the ARM translator, which is not free software.

  nodes.machine =
    { lib, pkgs, ... }:
    {
      imports = [ module ];
      nixpkgs.config.allowUnfreePredicate = package: lib.getName package == "libndk-translation";

      programs.apklander = {
        enable = true;
        settings = {
          appearance.dark_mode = "on";
          devices.camera = false;
          apps."com.android.calculator2".internet = false;
        };
      };
      # Waydroid uses these instead of downloading any.
      environment.etc."waydroid-extra/images".source = android;
      # A real download takes longer than logging in.
      systemd.services.apklander-download.preStart = "until [ -e /run/download-android ]; do sleep 0.2; done";

      users.users.alice.isNormalUser = true;
      services.getty.autologinUser = "alice";
      programs.sway.enable = true;
      programs.bash.loginShellInit = ''
        [ "$(tty)" != /dev/tty1 ] || exec sway
      '';
      # Drawn by the CPU, but can share buffers, which the daemon needs.
      environment.variables = {
        WLR_BACKENDS = "headless";
        WLR_LIBINPUT_NO_DEVICES = "1";
        WLR_RENDERER = "gles2";
        WLR_RENDERER_ALLOW_SOFTWARE = "1";
      };

      virtualisation = {
        cores = 6;
        memorySize = 6144;
        diskSize = 8192;
        qemu.options = [ "-vga none -device virtio-gpu-pci" ];
      };

      specialisation = {
        manual.configuration.programs.apklander = {
          autoStart = lib.mkForce false;
          armTranslator = null;
          settings = lib.mkForce { devices.microphone = false; };
        };
        off.configuration = {
          programs.apklander.enable = lib.mkForce false;
          virtualisation.waydroid.enable = true;
        };
      };
    };

  testScript = ''
    import json

    RUNTIME = "/run/user/$(id -u)"
    USER = f"XDG_RUNTIME_DIR={RUNTIME} DBUS_SESSION_BUS_ADDRESS=unix:path={RUNTIME}/bus"
    ANDROID = "waydroid shell --"
    OVERLAY = "/var/lib/waydroid/overlay/system"
    CORES = "/sys/fs/cgroup/lxc.payload.waydroid/cpuset.cpus"


    def alice(command):
        return f"su alice -c '{USER} {command}'"


    def is_running():
        machine.wait_until_succeeds(alice("apklander status") + " | grep -x 'Android is running'", timeout=300)


    def fixed_settings():
        call = "busctl --user -j call io.github.drazere.APKLander /io/github/drazere/APKLander io.github.drazere.APKLander Fixed"
        return sorted(json.loads(machine.succeed(alice(call)))["data"][0])


    machine.wait_until_succeeds(alice("systemctl --user is-active graphical-session.target"), timeout=120)

    with subtest("Android starts by itself after its download"):
        machine.wait_until_succeeds(alice("apklander status") + " 2>&1 | grep \"isn't downloaded yet\"", timeout=60)
        machine.succeed("touch /run/download-android")
        machine.wait_until_succeeds("grep libndk_translation /var/lib/waydroid/waydroid_base.prop", timeout=120)
        machine.succeed(f"test -e {OVERLAY}/etc/init/apklander.rc")
        # The virtual GPU has no 3D support, which Waydroid doesn't notice by itself.
        machine.succeed(
            "sed -i '/^.properties.$/a ro.hardware.gralloc = default\\nro.hardware.egl = swiftshader' /var/lib/waydroid/waydroid.cfg",
            "waydroid upgrade --offline",
        )
        is_running()

    with subtest("Fixed settings reach Android and can't be changed"):
        assert fixed_settings() == [
            "appearance.dark_mode", "apps.com.android.calculator2.internet", "devices.camera"
        ], fixed_settings()
        machine.fail(alice("apklander config devices.camera on"))
        machine.succeed(alice("apklander config devices.location off"))
        machine.wait_until_succeeds(f"{ANDROID} cmd uimode night | grep yes", timeout=30)
        machine.wait_until_succeeds(f"{ANDROID} cmd location is-location-enabled | grep false", timeout=30)

    with subtest("The number of cores can be limited"):
        machine.succeed(alice("apklander config performance.cores 2"))
        machine.wait_until_succeeds(f"test $(cat {CORES}) = 0-1", timeout=30)
        machine.wait_until_succeeds(f"test $({ANDROID} grep -c processor /system/etc/cpuinfo.arm64.txt) = 2", timeout=30)
        machine.succeed(alice("apklander config performance.cores all"))
        machine.wait_until_succeeds(f"test $(cat {CORES}) = 0-5", timeout=30)
        machine.wait_until_succeeds(f"test $({ANDROID} grep -c processor /system/etc/cpuinfo.arm64.txt) = 6", timeout=30)

    with subtest("Android's apps are in the menu"):
        entries = "~alice/.local/share/applications/io.github.drazere.APKLander.app"
        machine.succeed(f"grep -x 'Exec=apklander run --notify com.android.calculator2' {entries}.com.android.calculator2.desktop")

    with subtest("ARM apps are supported"):
        assert "arm64-v8a" in machine.succeed(f"{ANDROID} getprop ro.product.cpu.abilist")
        assert "libndk_translation.so" in machine.succeed(f"{ANDROID} getprop ro.dalvik.vm.native.bridge")

    with subtest("Android can stop, and opening an app starts it again"):
        machine.succeed(alice("apklander config performance.cores 3"))
        machine.succeed(alice("waydroid session stop"))
        machine.wait_until_succeeds(alice("apklander status") + " | grep -x 'Android is stopped'", timeout=60)
        machine.succeed(alice("apklander run com.android.calculator2"), timeout=300)
        # Software graphics can't share pictures, and the user is told so.
        machine.wait_until_succeeds("journalctl _UID=$(id -u alice) | grep \"Android can't use this computer's GPU\"", timeout=60)
        machine.succeed(f"test $(cat {CORES}) = 0-2")
        machine.succeed(alice("apklander config performance.cores all"))

    with subtest("Without autostart, Android starts when it's needed, and without a translator"):
        machine.succeed("/run/booted-system/specialisation/manual/bin/switch-to-configuration test >&2")
        machine.fail(f"test -e {OVERLAY}/lib64/libndk_translation.so")
        machine.succeed(alice("systemctl --user stop apklander"))
        assert "stopped" in machine.succeed(alice("apklander status"))
        assert fixed_settings() == ["devices.microphone"], fixed_settings()
        is_running()
        assert "arm64-v8a" not in machine.succeed(f"{ANDROID} getprop ro.product.cpu.abilist")
        machine.succeed("grep swiftshader /var/lib/waydroid/waydroid.cfg")

    with subtest("Turning it off removes it from Android"):
        machine.succeed("/run/booted-system/specialisation/off/bin/switch-to-configuration test >&2")
        machine.fail(f"test -e {OVERLAY}/etc/init/apklander.rc")
        machine.fail("test -e /var/lib/waydroid/apklander-files")
        machine.succeed("test -e /var/lib/waydroid/waydroid.cfg")
  '';
}
