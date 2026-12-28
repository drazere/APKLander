#!/usr/bin/env bash
# Build FFmpeg and its "checkasm" self-test as ARM64 Android programs, in $OUT/arm-video.
#
#   scripts/remote android probes/arm-video/build.sh
set -euo pipefail
version=8.1.4
sha256=8155bdaf6640bfcec206d543a152832d1737a225eb64edf7d9e4f912f0f04bac
out=${OUT:?}/arm-video
mkdir -p "$out"
cd "$out"

if [ ! -d "ffmpeg-$version" ]; then
  curl -fsSL -o ffmpeg.tar.xz "https://ffmpeg.org/releases/ffmpeg-$version.tar.xz"
  echo "$sha256  ffmpeg.tar.xz" | sha256sum --check --quiet
  tar -xf ffmpeg.tar.xz
fi
build=$out/build
mkdir -p "$build"
cd "$build"

tools=$(echo "$ANDROID_NDK_ROOT"/toolchains/llvm/prebuilt/*/bin)
if [ ! -f ffbuild/config.mak ]; then
  "$out/ffmpeg-$version/configure" --target-os=android --arch=aarch64 --enable-cross-compile \
    --cc="$tools/aarch64-linux-android33-clang" --cxx="$tools/aarch64-linux-android33-clang++" \
    --ar="$tools/llvm-ar" --nm="$tools/llvm-nm" --ranlib="$tools/llvm-ranlib" --strip="$tools/llvm-strip" \
    --host-cc=cc --disable-autodetect --disable-doc --disable-network \
    --disable-everything --enable-protocol=file,pipe --enable-demuxer=mov,matroska \
    --enable-decoder=h264,hevc,vp8,vp9,aac,mp3,opus --enable-parser=h264,hevc,vp8,vp9,aac,opus \
    --enable-muxer=framemd5,null,rawvideo --enable-encoder=rawvideo,wrapped_avframe,pcm_s16le \
    --enable-filter=scale,format,null,aresample,anull >configure.log || { tail -n 20 configure.log ffbuild/config.log; exit 1; }
fi
jobs=$(($(nproc) > 2 ? $(nproc) - 1 : 1))
nice make -j$jobs ffmpeg tests/checkasm/checkasm >make.log 2>&1 || { grep -iE 'error|undefined' make.log | head -n 20; exit 1; }
cp ffmpeg tests/checkasm/checkasm "$out/"
"$tools/llvm-strip" "$out/ffmpeg" "$out/checkasm"
ls -l "$out/ffmpeg" "$out/checkasm"
