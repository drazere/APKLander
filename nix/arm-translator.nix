# Google's ARM translator for Android 13. APKLander doesn't contain it, because it isn't free software.
{ lib, fetchzip }:
let
  revision = "68734c52556d3d7a6db34c603dd9276915c29f2f";
in
fetchzip {
  name = "libndk-translation";
  url = "https://github.com/supremegamers/vendor_google_proprietary_ndk_translation-prebuilt/archive/${revision}.zip";
  hash = "sha256-hYpCOuyL/XkjONU7KfE6CU+14jbSzp9JBc8NmET6jXw=";
  meta = {
    description = "Runs ARM libraries in Android on x86 computers";
    license = lib.licenses.unfree;
    platforms = [ "x86_64-linux" ];
  };
}
