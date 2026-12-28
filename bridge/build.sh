#!/usr/bin/env bash
# Builds bridge.jar and libbridge.so into $OUT/bridge. Run inside the "android" dev shell.
set -euo pipefail
cd "$(dirname "$0")"
out=$OUT/bridge
rm -rf "$out" && mkdir -p "$out"/{stubs,classes}
sdk=$ANDROID_HOME/platforms/android-33/android.jar
build_tools=("$ANDROID_HOME"/build-tools/*)
kotlin=$(dirname "$(dirname "$(readlink -f "$(command -v kotlinc)")")")

"$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin/clang++" --target=x86_64-linux-android33 \
  -std=c++20 -shared -fPIC -O2 -Wall -Wextra -Werror -static-libstdc++ -Wl,--gc-sections -s \
  -o "$out/libbridge.so" native/bridge.cpp -lnativewindow -landroid &
native=$!

javac --release 11 -Xlint:-options -cp "$sdk" -d "$out/stubs" stubs/android/app/*.java
kotlinc -no-jdk -Werror -jvm-target 11 -cp "$sdk:$out/stubs" -d "$out/classes.jar" src

# R8 also drops the parts of Kotlin's standard library that aren't used.
stdlib=$(find "$kotlin" -name kotlin-stdlib.jar | head -1)
java -cp "${build_tools[-1]}/lib/d8.jar" com.android.tools.r8.R8 --release --min-api 33 \
  --lib "$sdk" --lib "$out/stubs" --pg-conf rules.pro --output "$out/bridge.jar" "$out/classes.jar" "$stdlib"

wait $native
ls -l "$out"/bridge.jar "$out"/libbridge.so
