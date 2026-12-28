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
      };

      formatter.${system} = pkgs.nixfmt;
    };
}
