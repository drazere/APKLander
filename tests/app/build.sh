#!/usr/bin/env bash
# Builds small apps for testing how APKLander installs apps, into $OUT/test-apps. Run inside the "android" dev shell.
# They can also pretend to be a chat app or to play music, see Chat.java and Player.java.
#
#   arm.apk          Only for 64-bit ARM
#   arm-update.apk   A newer version of it
#   arm-foreign.apk  The same app, but signed by someone else
#   arm32.apk        Only for 32-bit ARM
#   needs-newer.apk  Needs a newer Android than Waydroid has
#   parts.xapk       Only for ARM, in several parts, with an expansion file
#   parts.apks       For ARM and x86, in several parts
#   only-part.apk    One part of parts.xapk
#   not-an-app.apk   Just text
set -euo pipefail
cd "$(dirname "$0")"
out=$OUT/test-apps
rm -rf "$out" && mkdir -p "$out/work"
work=$out/work
sdk=$ANDROID_HOME/platforms/android-33/android.jar
build_tools=("$ANDROID_HOME"/build-tools/*)
tools=${build_tools[-1]}
clang=$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin/clang

# Unlike "wait", this fails if one of them did.
wait_for_all() {
  local job
  for job in $(jobs -p); do wait "$job"; done
}

for abi in arm64-v8a:aarch64-linux-android armeabi-v7a:armv7a-linux-androideabi x86_64:x86_64-linux-android; do
  mkdir -p "$work/native/${abi%:*}/lib/${abi%:*}"
  "$clang" --target="${abi#*:}26" -shared -fPIC -O2 -Wall -Wextra -Werror -s \
    -o "$work/native/${abi%:*}/lib/${abi%:*}/libtest.so" native.c &
done
for name in ours foreign; do
  keytool -genkeypair -keystore "$work/$name.jks" -storepass password -alias key -keyalg RSA -keysize 2048 \
    -validity 36500 -dname "CN=$name" 2>/dev/null &
done
mkdir "$work/classes" "$work/dex"
javac --release 11 -Xlint:-options -cp "$sdk" -d "$work/classes" Main.java Chat.java Player.java
java -cp "$tools/lib/d8.jar" com.android.tools.r8.D8 --min-api 26 --lib "$sdk" --output "$work/dex" \
  "$work"/classes/io/github/drazere/apklander/test/*.class
wait_for_all

mkdir -p "$work/res/drawable" "$work/res/drawable-xxhdpi"
cat >"$work/res/drawable/icon.xml" <<X
<shape xmlns:android="http://schemas.android.com/apk/res/android" android:shape="oval">
    <solid android:color="#ff7043" /><size android:width="48dp" android:height="48dp" />
</shape>
X
"$tools/aapt2" compile --dir "$work/res" -o "$work/res.zip"

sign() { # $1: key, $2: APK
  "$tools/zipalign" -f 4 "$2" "$2.aligned"
  "$tools/apksigner" sign --ks "$work/$1.jks" --ks-pass pass:password --in "$2.aligned" --out "$2"
  rm -f "$2.aligned" "$2.idsig"
}

app() { # $1: output, $2: package, $3: label, $4: version, $5: minimum API level, $6: key, then processors
  local target=$1 key=$6
  sed "s/@package@/$2/; s/@label@/$3/; s/@version@/$4/g; s/@minimum@/$5/" AndroidManifest.xml >"$target.xml"
  "$tools/aapt2" link -I "$sdk" --manifest "$target.xml" -o "$target" "$work/res.zip"
  (cd "$work/dex" && zip -q "$target" classes.dex)
  shift 6
  for abi; do (cd "$work/native/$abi" && zip -qr "$target" lib); done
  sign "$key" "$target"
  rm "$target.xml"
}

processor_part() { # $1: output, $2: package, $3: processor
  cat >"$1.xml" <<X
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="$2"
    android:versionCode="1" split="config.${3//-/_}">
    <application android:hasCode="false" android:extractNativeLibs="true" />
</manifest>
X
  "$tools/aapt2" link -I "$sdk" --manifest "$1.xml" -o "$1"
  (cd "$work/native/$3" && zip -qr "$1" lib)
  sign ours "$1"
  rm "$1.xml"
}

arm=io.github.drazere.apklander.test.arm
app "$out/arm.apk" $arm "ARM test" 1 26 ours arm64-v8a &
app "$out/arm-update.apk" $arm "ARM test" 2 26 ours arm64-v8a &
app "$out/arm-foreign.apk" $arm "ARM test" 3 26 foreign arm64-v8a &
app "$out/arm32.apk" "${arm}32" "ARM test, 32 bits" 1 26 ours armeabi-v7a &
app "$out/needs-newer.apk" "$arm.newer" "Too new" 1 36 ours arm64-v8a &

xapk=io.github.drazere.apklander.test.xapk
apks=io.github.drazere.apklander.test.apks
mkdir -p "$work/xapk/Android/obb/$xapk" "$work/apks/splits"
app "$work/xapk/$xapk.apk" $xapk "Parts test" 1 26 ours &
processor_part "$work/xapk/config.arm64_v8a.apk" $xapk arm64-v8a &
processor_part "$work/xapk/config.armeabi_v7a.apk" $xapk armeabi-v7a &
app "$work/apks/splits/base-master.apk" $apks "More parts test" 1 26 ours &
processor_part "$work/apks/splits/base-arm64_v8a.apk" $apks arm64-v8a &
processor_part "$work/apks/splits/base-x86_64.apk" $apks x86_64 &
wait_for_all
echo "expansion works" >"$work/xapk/Android/obb/$xapk/main.1.$xapk.obb"
echo "{\"package_name\": \"$xapk\"}" >"$work/xapk/manifest.json"
(cd "$work/xapk" && zip -qr "$out/parts.xapk" .)
(cd "$work/apks" && zip -qr0 "$out/parts.apks" .)
cp "$work/xapk/config.arm64_v8a.apk" "$out/only-part.apk"
echo "just text" >"$out/not-an-app.apk"
rm -r "$work"
ls -l "$out"
