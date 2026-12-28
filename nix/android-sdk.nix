# The parts of the Android SDK that the bridge is built with. The nixpkgs used for this has to accept its license.
{ androidenv }:
(androidenv.composeAndroidPackages {
  # Android 13, the version Waydroid's current image is based on.
  platformVersions = [ "33" ];
  abiVersions = [ "x86_64" ];
  includeNDK = true;
  includeCmake = false;
  includeEmulator = false;
  includeSystemImages = false;
}).androidsdk
