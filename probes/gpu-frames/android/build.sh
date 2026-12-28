#!/usr/bin/env bash
# Builds probe.jar and libprobe.so into $OUT/probe. Run inside the "android" dev shell.
set -euo pipefail
cd "$(dirname "$0")"
out=$OUT/probe
rm -rf "$out" && mkdir -p "$out/classes"
jar=$ANDROID_HOME/platforms/android-33/android.jar
clang=$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin/clang
d8=$(echo "$ANDROID_HOME"/build-tools/*/d8)

"$clang" --target=x86_64-linux-android33 -shared -fPIC -O2 -Wall -o "$out/libprobe.so" probe.c \
  -lnativewindow -landroid
javac --release 11 -Xlint:-options -cp "$jar" -d "$out/classes" Probe.java
"$d8" --lib "$jar" --min-api 33 --output "$out/probe.jar" "$out"/classes/*.class
ls -l "$out"
