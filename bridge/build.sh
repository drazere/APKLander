#!/usr/bin/env bash
# Builds bridge.jar, libbridge.so and keyboard.apk into $OUT/bridge. Run inside the "android" dev shell.
set -euo pipefail
cd "$(dirname "$0")"
out=$OUT/bridge
rm -rf "$out" && mkdir -p "$out"/{stubs,classes,keyboard}
sdk=$ANDROID_HOME/platforms/android-33/android.jar
build_tools=("$ANDROID_HOME"/build-tools/*)
tools=${build_tools[-1]}
kotlin=$(dirname "$(dirname "$(readlink -f "$(command -v kotlinc)")")")

"$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin/clang++" --target=x86_64-linux-android33 \
  -std=c++20 -shared -fPIC -O2 -Wall -Wextra -Werror -static-libstdc++ -Wl,--gc-sections -s \
  -o "$out/libbridge.so" native/bridge.cpp -lnativewindow -landroid &
native=$!

# Android accepts any signature for an app that comes with it. The key is thrown away, so nobody can sign an app that
# would replace this one.
build_keyboard() (
  set -e
  apk=$out/keyboard.apk work=$out/keyboard
  keytool -genkeypair -keystore "$work/key.jks" -storepass password -alias key -keyalg RSA -keysize 2048 \
    -validity 36500 -dname "CN=APKLander" 2>/dev/null &
  key=$!
  "$tools/aapt2" compile --dir keyboard/res -o "$work/res.zip"
  "$tools/aapt2" link -I "$sdk" --manifest keyboard/AndroidManifest.xml -o "$apk" "$work/res.zip"
  javac --release 11 -Xlint:-options -cp "$sdk" -d "$work" keyboard/Keyboard.java
  java -cp "$tools/lib/d8.jar" com.android.tools.r8.D8 --release --min-api 33 --lib "$sdk" --output "$work" \
    "$work"/io/github/drazere/apklander/keyboard/*.class
  jar -uMf "$apk" -C "$work" classes.dex
  "$tools/zipalign" -f 4 "$apk" "$work/aligned.apk"
  wait $key
  "$tools/apksigner" sign --ks "$work/key.jks" --ks-pass pass:password --v4-signing-enabled false \
    --in "$work/aligned.apk" --out "$apk"
  rm -r "$work"
)
build_keyboard &
keyboard=$!

javac --release 11 -Xlint:-options -cp "$sdk" -d "$out/stubs" stubs/android/app/*.java
kotlinc -no-jdk -Werror -jvm-target 11 -cp "$sdk:$out/stubs" -d "$out/classes.jar" src

# R8 also drops the parts of Kotlin's standard library that aren't used.
stdlib=$(find "$kotlin" -name kotlin-stdlib.jar | head -1)
java -cp "$tools/lib/d8.jar" com.android.tools.r8.R8 --release --min-api 33 \
  --lib "$sdk" --lib "$out/stubs" --pg-conf rules.pro --output "$out/bridge.jar" "$out/classes.jar" "$stdlib"

wait $native
wait $keyboard
ls -l "$out"/{bridge.jar,libbridge.so,keyboard.apk}
