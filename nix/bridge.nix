# The part of APKLander that runs inside Android.
{
  lib,
  stdenvNoCC,
  callPackage,
  jdk17_headless,
  kotlin,
}:
let
  sdk = callPackage ./android-sdk.nix { };
in
stdenvNoCC.mkDerivation {
  pname = "apklander-bridge";
  version = "0.1.0";
  src = lib.fileset.toSource {
    root = ../.;
    fileset = lib.fileset.unions [
      ../bridge
      ../setup/apklander.rc
      ../setup/google-id.sh
      ../setup/vintf.xml
    ];
  };

  nativeBuildInputs = [
    jdk17_headless
    kotlin
  ];
  env = {
    ANDROID_HOME = "${sdk}/libexec/android-sdk";
    ANDROID_NDK_ROOT = "${sdk}/libexec/android-sdk/ndk-bundle";
  };

  buildPhase = ''
    runHook preBuild
    export HOME=$TMPDIR OUT=$TMPDIR/out
    bash bridge/build.sh
    runHook postBuild
  '';
  installPhase = ''
    runHook preInstall
    install -Dm644 -t $out "$OUT"/bridge/{bridge.jar,libbridge.so,keyboard.apk} setup/{apklander.rc,google-id.sh,vintf.xml}
    runHook postInstall
  '';
  # These files are for Android, so nothing in them may be changed for this system.
  dontFixup = true;
  allowedReferences = [ ];

  meta = {
    description = "Part of APKLander that runs inside Android";
    license = lib.licenses.gpl3Plus;
    platforms = [ "x86_64-linux" ];
  };
}
