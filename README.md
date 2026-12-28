# APKLander

Run Android apps as ordinary windows on a Wayland desktop, with no Android home screen.

**Status:** early development. There is nothing to install yet, but apps already open in their own windows.

What works, on Wayland desktops with Waydroid 1.6:

- Several apps at once, each in its own resizable window, drawn by the GPU without copying frames
- Mouse, touch, scrolling and keyboard. Escape and the mouse's side button go back
- Apps made only for ARM, once a translator is installed
- Android wakes up when an app opens
- Installed apps are in the desktop's app menu, with their own icons and a small Android badge
- Apps follow the desktop's dark mode and this computer's time zone
- The internet can be turned off for one app or for all of them
- The camera, microphone and location can be turned off for all apps
- A settings panel for all of that, which can also stop, reset and uninstall apps

What doesn't yet: notifications, the clipboard, installing apps from the panel, keyboard layouts other than US, and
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

The settings panel needs Qt 6.8 or newer, KDE Frameworks and Kirigami Addons:

```sh
nix develop .#panel -c cmake -S panel -B build/panel -G Ninja
nix develop .#panel -c cmake --build build/panel
nix develop .#panel -c build/panel/apklander-settings
```

`apklander config` lists all settings and changes them. They are in `~/.config/apklander/config.toml`, which can
also be edited by hand. Changes apply right away:

```toml
[appearance]
dark_mode = "desktop"

[devices]
camera = false

[apps."org.videolan.vlc"]
internet = false
```

| Folder | What it holds |
|---|---|
| `crates/apklander` | The daemon and the command line |
| `crates/virtual-input` | A virtual mouse and keyboard for tests |
| `bridge` | The part that runs inside Android |
| `panel` | The settings panel |
| `docs/protocol.md` | How those two talk to each other |
| `probes` | Early experiments |

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

The Android robot is reproduced or modified from work created and shared by Google and used according to terms
described in the [Creative Commons 3.0 Attribution License](https://creativecommons.org/licenses/by/3.0/).
