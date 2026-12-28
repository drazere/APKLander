# APKLander

Run Android apps as ordinary windows on a Wayland desktop, with no Android home screen.

**Status:** early development. There is nothing to install yet, but apps already open in their own windows.

What works, on Wayland desktops with Waydroid 1.6:

- Several apps at once, each in its own resizable window, drawn by the GPU without copying frames
- Mouse, touch, scrolling and keyboard. Escape and the mouse's side button go back
- Apps made only for ARM, once a translator is installed. Video can show blocky errors in them, so install the x86_64
  version of an app when there is one
- Android wakes up when an app opens

What doesn't yet: notifications, the clipboard, launcher icons, the settings panel, keyboard layouts other than US, and
title bars on GNOME.

## Trying it from source

You need Waydroid with a running session, and Nix for the build tools.

```sh
# Build. The results are in $OUT/bridge and target/.
nix develop .#android -c env OUT="$PWD/build" bridge/build.sh
nix develop -c cargo build --release

# Run the Android part, and leave it running.
scripts/dev/bridge build/bridge

# In a second terminal, run the daemon. Then open apps from a third one.
target/x86_64-unknown-linux-musl/release/apklander daemon
target/x86_64-unknown-linux-musl/release/apklander run com.android.calculator2
```

`scripts/dev/arm-translator install` adds the ARM translator to Waydroid. Read it first, because it uses root.

| Folder | What it holds |
|---|---|
| `crates/apklander` | The daemon and the command line |
| `crates/virtual-input` | A virtual mouse and keyboard for tests |
| `bridge` | The part that runs inside Android |
| `docs/protocol.md` | How those two talk to each other |
| `probes` | Early experiments |

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
