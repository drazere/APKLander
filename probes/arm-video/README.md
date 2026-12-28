# Probe: does the ARM translator decode video correctly?

VLC's ARM64 build showed blocky errors that built up between keyframes, while its x86_64 build was clean. This test
finds out whether the translator calculates something wrong.

- `build.sh` builds FFmpeg and its self-test `checkasm` for ARM64 Android. `checkasm` compares every hand-written ARM
  routine with a plain C version.
- `run.sh` runs both inside Android through ADB, without root and without installing the translator, and compares each
  decoded frame with FFmpeg on Linux.

**Result, 2026-12-28:** the translator is correct. All frames match and all 2868 self-tests pass.

The errors came from what ARM apps are told about the CPU. They don't see the real `/proc/cpuinfo`, but a file that comes
with the translator, which describes two very slow cores. On such a CPU, VLC skips deblocking for most frames to save
time. `scripts/dev/arm-translator cpuinfo` writes the real number of cores and the real speed, and the picture is clean.

Programs without shared libraries hang in the translator at startup, so these are linked like normal Android programs.
