#!/usr/bin/env bash
# Usage: run.sh DIR SECONDS COMPONENT [WIDTH HEIGHT DPI]
#
# DIR holds the built probe.jar, libprobe.so and gpu-frames-host. Needs adb, already connected.
set -euo pipefail
dir=$1 seconds=$2 component=$3 width=${4:-900} height=${5:-1200} dpi=${6:-200}
remote=/data/local/tmp
socket=apklander-probe.sock

adb push "$dir/probe.jar" "$dir/libprobe.so" "$remote/" >/dev/null
adb shell "CLASSPATH=$remote/probe.jar exec app_process / Probe $remote/$socket $component $width $height $dpi" &
android=$!
trap 'kill $android 2>/dev/null || true' EXIT

# Android's data folder is visible on the host, so its Unix sockets can be used from here.
path=$HOME/.local/share/waydroid/data/local/tmp/$socket
for _ in $(seq 50); do [ -S "$path" ] && break; sleep 0.1; done
"$dir/gpu-frames-host" "$path" "$seconds"
