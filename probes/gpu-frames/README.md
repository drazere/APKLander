# Probe: GPU frames without copying

Answers one question: can an Android app's frames reach a Wayland window as GPU
buffers, without being copied?

- `android/` runs an app on its own virtual display and sends every frame's buffer handle over a Unix
  socket. It runs as Android's `shell` user through ADB, so it needs no root.
- `host/` receives the handles and gives them to the compositor through `linux-dmabuf`.

This is throwaway test code. `run.sh` builds nothing; build with `scripts/remote` first.
