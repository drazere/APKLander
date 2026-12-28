# Small Android apps for the test in test.nix.
{
  lib,
  stdenvNoCC,
  callPackage,
  jdk17_headless,
  zip,
}:
let
  sdk = callPackage ./android-sdk.nix { };
in
stdenvNoCC.mkDerivation {
  name = "apklander-test-apps";
  src = lib.fileset.toSource {
    root = ../tests/app;
    fileset = ../tests/app;
  };

  nativeBuildInputs = [
    jdk17_headless
    zip
  ];
  env = {
    ANDROID_HOME = "${sdk}/libexec/android-sdk";
    ANDROID_NDK_ROOT = "${sdk}/libexec/android-sdk/ndk-bundle";
  };

  buildPhase = ''
    runHook preBuild
    export HOME=$TMPDIR OUT=$TMPDIR/out
    bash build.sh
    runHook postBuild
  '';
  installPhase = ''
    runHook preInstall
    cp -r "$OUT/test-apps" $out
    runHook postInstall
  '';
  dontFixup = true;
}
