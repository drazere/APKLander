{
  description = "APKLander: Android apps as normal Linux windows";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.05";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { nixpkgs, rust-overlay, ... }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
      };

      # Used only for the Android SDK, whose license the project owner accepted on 2026-12-28.
      androidPkgs = import nixpkgs {
        inherit system;
        config = {
          allowUnfree = true;
          android_sdk.accept_license = true;
        };
      };

      # The daemon ships as one static binary, so it targets musl.
      rust = pkgs.rust-bin.stable.latest.default.override {
        targets = [ "x86_64-unknown-linux-musl" ];
      };

      android = androidPkgs.androidenv.composeAndroidPackages {
        # Android 13, the version Waydroid's current image is based on.
        platformVersions = [ "33" ];
        abiVersions = [ "x86_64" ];
        includeNDK = true;
        includeCmake = false;
        includeEmulator = false;
        includeSystemImages = false;
      };
      sdk = "${android.androidsdk}/libexec/android-sdk";
    in
    {
      devShells.${system} = {
        default = pkgs.mkShell {
          packages = [ rust ];
          CARGO_BUILD_TARGET = "x86_64-unknown-linux-musl";
        };

        android = pkgs.mkShell {
          packages = [
            android.androidsdk
            pkgs.jdk17_headless
            pkgs.kotlin
          ];
          ANDROID_HOME = sdk;
          ANDROID_NDK_ROOT = "${sdk}/ndk-bundle";
        };

        panel = pkgs.mkShell {
          packages = [
            pkgs.cmake
            pkgs.ninja
            pkgs.kdePackages.extra-cmake-modules
          ];
          buildInputs = with pkgs.kdePackages; [
            qtbase
            qtdeclarative
            qtsvg
            kirigami
            kirigami-addons
            qqc2-desktop-style
            breeze
            breeze-icons
            kcolorscheme
          ];
          dontWrapQtApps = true;
          # Every library has a folder of its own, so Qt has to be told where they all are.
          shellHook = ''
            for path in ''${NIXPKGS_CMAKE_PREFIX_PATH//:/ }; do
              [ ! -d "$path/lib/qt-6/qml" ] || export QML_IMPORT_PATH=$path/lib/qt-6/qml:$QML_IMPORT_PATH
              [ ! -d "$path/lib/qt-6/plugins" ] || export QT_PLUGIN_PATH=$path/lib/qt-6/plugins:$QT_PLUGIN_PATH
              [ ! -d "$path/share" ] || export XDG_DATA_DIRS=$path/share:$XDG_DATA_DIRS
            done
          '';
        };
      };

      formatter.${system} = pkgs.nixfmt;
    };
}
