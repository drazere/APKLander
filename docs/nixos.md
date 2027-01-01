# APKLander on NixOS

Add the flake and its module to your configuration:

```nix
{
  inputs.apklander.url = "github:drazere/APKLander";

  outputs = { nixpkgs, apklander, ... }: {
    nixosConfigurations.my-computer = nixpkgs.lib.nixosSystem {
      modules = [
        ./configuration.nix
        apklander.nixosModules.default
      ];
    };
  };
}
```

Then turn it on. This also sets up Waydroid and downloads Android if that wasn't done before:

```nix
{
  programs.apklander = {
    enable = true;

    # Everything below is optional.
    autoStart = true;           # false: Android starts with the first app or the panel
    armTranslator = "libndk";   # null: no ARM apps. Needs allowUnfree, because it belongs to Google
    settingsPanel = true;
    downloadAndroid = true;     # false: press "Download Android" in the panel when you want it
    googlePlay = false;         # true: download Android with Google's Play Store. Only for the first download
    waydroid = "apklander";     # "original": without APKLander's fixes for Android. Only for the first download

    # Whatever is set here can't be changed in the panel. Everything else can.
    settings = {
      appearance.dark_mode = "on";
      devices.location = false;
      performance.cores = 4;
      hibernation.sleep_after = "never";   # keep Android awake for messages. Or minutes without an app
      hibernation.sleep_on_battery = true; # but sleep on battery power
      apps."org.videolan.vlc".internet = false;
      apps."com.example.game".notifications = false;
    };
  };
}
```

`nixos-rebuild` checks the settings, so a typo is an error there. Updates and changes to the ARM translator restart
Android. Turning APKLander off keeps your Android apps and their data. If you still use Waydroid without it, leave the
module in place, because it then removes APKLander's files from Android.

Building it from source downloads parts of the Android SDK, which has
[its own license](https://developer.android.com/studio/terms).
