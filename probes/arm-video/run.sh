#!/usr/bin/env bash
# Decode a video with an ARM64 FFmpeg inside Android and compare every frame with FFmpeg on Linux.
#
#   probes/arm-video/run.sh TRANSLATOR PROGRAMS VIDEO [FRAMES]
#
# TRANSLATOR is the "prebuilts" folder of a libndk release, which doesn't have to be installed. PROGRAMS holds the
# ffmpeg and checkasm that build.sh made. Set ANDROID_SERIAL first, and have adb and ffmpeg in PATH.
set -euo pipefail
translator=$1 programs=$2 video=$3 frames=${4:-700}
remote=/data/local/tmp/arm-video
runner=ndk_translation_program_runner_binfmt_misc_arm64
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

on_android() { # $1: program, then its arguments
  local program=$1
  shift
  adb shell "cd $remote && LD_LIBRARY_PATH=$remote/translator ./translator/$runner $remote/$program $remote/$program $*"
}

adb shell "mkdir -p $remote/translator"
adb push "$translator/bin/$runner" "$translator"/lib64/libndk_translation*.so "$remote/translator/" >/dev/null
adb push "$programs/ffmpeg" "$programs/checkasm" "$remote/" >/dev/null
adb push "$video" "$remote/video" >/dev/null
adb shell "chmod 755 $remote/ffmpeg $remote/checkasm $remote/translator/$runner"

decode="-map 0:v -c:v rawvideo -frames:v $frames -f framemd5"
# shellcheck disable=SC2086
ffmpeg -v error -y -i "$video" $decode "$work/linux" </dev/null
on_android ffmpeg -v error -y -threads 4 -i $remote/video "$decode" $remote/frames
adb pull $remote/frames "$work/android" >/dev/null
if cmp -s <(grep -v '^#' "$work/linux") <(grep -v '^#' "$work/android"); then
  echo "All $(grep -vc '^#' "$work/android") frames are the same."
else
  echo "Different frames: $(diff <(grep -v '^#' "$work/linux") <(grep -v '^#' "$work/android") | grep -c '^>' || true)"
fi
on_android checkasm 1 | tail -n 1
