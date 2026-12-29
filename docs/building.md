# Building APKLander

You need Waydroid with a running session, and Nix for the build tools.

```sh
# Build. The results are in $OUT/bridge and target/.
nix develop .#android -c env OUT="$PWD/build" bridge/build.sh
nix develop -c cargo build --release

# Run the Android part, and leave it running.
scripts/dev/bridge build/bridge

# In a second terminal, run the daemon. Then open apps from a third one.
export APKLANDER_BRIDGE=~/.local/share/waydroid/data/local/tmp/apklander-dev/bridge.sock
target/x86_64-unknown-linux-musl/release/apklander daemon
target/x86_64-unknown-linux-musl/release/apklander run com.android.calculator2
```

To install the Android part instead, so that Android starts it by itself, also with the ARM translator:

```sh
cp setup/{apklander.rc,google-id.sh,vintf.xml} build/bridge/
sudo setup/apklander-setup install --bridge build/bridge --arm-translator download
```

Read that script first, because it uses root. `sudo setup/apklander-setup remove` undoes it. Apps that are
turned off stay off then, so turn them on again first.

The settings panel needs Qt 6.8 or newer, KDE Frameworks and Kirigami Addons:

```sh
nix develop .#panel -c cmake -S panel -B build/panel -G Ninja
nix develop .#panel -c cmake --build build/panel
nix develop .#panel -c build/panel/apklander-settings
```

## Building packages

`packaging/build` makes the packages on the system they are for. `packaging/publish` signs them and adds them to a
repository. Both say what they need if you run them without anything else.

## What is where

| Folder | What it holds |
|---|---|
| `crates/apklander` | The daemon and the command line |
| `crates/virtual-input` | A virtual mouse and keyboard for tests |
| `bridge` | The part that runs inside Android |
| [`docs/protocol.md`](protocol.md) | How the daemon and the bridge talk to each other |
| `panel` | The settings panel |
| `setup` | What puts the bridge into Waydroid, as root |
| `data` | Service files |
| `packaging` | Recipes for packages on Arch, Debian, Ubuntu and Fedora |
| `nix` | The Nix packages, the NixOS module and a test of it in a virtual machine |
| `tests/app` | Small Android apps for testing how apps are installed |
| `probes` | Early experiments |
