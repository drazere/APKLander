# APKLander

Run Android apps as ordinary windows on a Wayland desktop, with no Android home screen.

**Status:** early development. There are [packages](#installing-apklander) for Arch, Debian, Ubuntu and Fedora, and a
module for [NixOS](#nixos).

What works, on Wayland desktops with Waydroid 1.6:

- Several apps at once, each in its own resizable window, drawn by the GPU without copying frames
- Mouse, touch, scrolling and keyboard. Escape and the mouse's side button go back
- Right click, which opens the menus that apps show when something is held down
- Copying text between the desktop and apps, in the directions you choose
- The desktop's keyboard layout, with accents, the Compose key and other alphabets
- Apps made only for ARM, once a translator is installed
- Installing `.apk`, `.xapk`, `.apks` and `.apkm` files with a double click, from the panel or with a command
- Apps from Google Play without a Google account, through Aurora Store, which the panel sets up. microG as well, for apps
  that need Google's services. Or Google's own Play Store and services instead
- Android wakes up when an app opens
- Installed apps are in the desktop's app menu, with their own icons and a small Android badge. The apps that came with
  Android can be there too. Waydroid's own entries for apps are hidden, because they open Android's whole screen. To get
  one back, set `NoDisplay=false` in `~/.local/share/applications/waydroid.NAME.desktop`
- Apps follow the desktop's dark mode and this computer's time zone
- Notifications of apps show up like those of other programs. A click opens the right chat or email, buttons work, and
  on desktops that can do that, you can reply right there. They can be turned off for one app or for all of them
- The desktop's player controls and media keys work for music and videos in apps, and show the title and cover. Music goes
  on when you close the app's window, and Android stays awake until it's paused
- The internet can be turned off for one app or for all of them
- The camera, microphone and location can be turned off for all apps
- The number of CPU cores Android may use can be limited, and the panel shows how many it's using
- Apps can be allowed to play VP9 videos in 1440p or 2160p (4K). This takes more of the processor, so it's 1080p unless you
  change it. YouTube's own app still stops at 1080p, because it uses another decoder
- Android sleeps a minute after the last app closes, and its memory moves to swap 10 minutes later. It can also stop
  completely after some time. All of these times can be changed, and each step can be done right away
- The panel shows how much memory each app uses, and can end one app or all that you don't use
- Memory that Android doesn't use goes back to the computer while you use apps. There are three levels: light forgets files
  that weren't used for a while, moderate also moves closed apps to swap, and heavy ends closed apps instead and moves
  unused parts of Android to swap. It's light unless you change it, and needs Linux 6.9 or newer to forget files
- Apps can be turned off, so that they never run. The panel lists what came with Android and has no use on a computer, like
  Android Auto or Google's Assistant. It can turn all of that off at once
- Android can also stay awake, so that messages arrive while no app is open. On battery it can still sleep
- A settings panel for all of that, which can also stop, reset and uninstall apps
- Android starts at login, or when it's first needed

What doesn't yet: title bars on GNOME, X11 desktops, and graphics cards that run with NVIDIA's own driver, which Waydroid
doesn't support.

## Installing APKLander

There are two packages: `apklander`, and `apklander-settings` with the panel. For NixOS, see [below](#nixos).

**Arch**. APKLander has a [repository](https://github.com/drazere/apklander-packages) for pacman, so new versions come
with your other updates. The first three commands make pacman trust its key, and the next one adds it:

```sh
curl -O https://drazere.github.io/apklander-packages/apklander.asc
sudo pacman-key --add apklander.asc
sudo pacman-key --lsign-key B6DC29C6D98CEE1205AB1757143355D9F9EA3D96
printf '\n[apklander]\nServer = https://drazere.github.io/apklander-packages/arch/$arch\n' | sudo tee -a /etc/pacman.conf
sudo pacman -Syu apklander-settings
```

**Fedora 45**. The same repository has packages for dnf, which also updates them with everything else:

```sh
sudo dnf config-manager addrepo --from-repofile=https://drazere.github.io/apklander-packages/fedora/apklander.repo
sudo dnf install apklander-settings
```

It asks whether to trust the key. The fingerprint has to be `B6DC29C6D98CEE1205AB1757143355D9F9EA3D96`.

For Debian and Ubuntu, download both packages from the
[latest release](https://github.com/drazere/APKLander/releases/latest), and run the commands in the folder with the
downloads. These don't update by themselves yet.

**Debian 13**. Waydroid is in Debian's [backports](https://backports.debian.org/Instructions/), so add those first:

```sh
echo 'deb http://deb.debian.org/debian trixie-backports main' | sudo tee /etc/apt/sources.list.d/backports.list
sudo apt update
sudo apt install ./apklander_*.deb ./apklander-settings_*.deb
```

**Ubuntu 26.04 and 26.10**. On 26.04, first add
[Waydroid's own repository](https://docs.waydro.id/usage/install-on-desktops). Then:

```sh
sudo apt install ./apklander_*.deb ./apklander-settings_*.deb
```

After that, open **APKLander** from the menu and press **Download Android…**, or run `apklander download`. That's needed
once, and downloads 1 GB, or 1.4 GB with Google Play. It tries several servers and uses the fastest. If the connection
breaks off, it goes on where it stopped. It includes the translator for ARM apps, which belongs to Google and isn't free
software. Fedora asks for an administrator's password first. If you already use Waydroid, APKLander uses the Android you
have, and adds the translator if there is none.

To start Android at login, and not with the first app: `systemctl --user enable apklander`. Removing the packages keeps
your Android apps and their data.

To build the packages yourself, use `packaging/build` on the system they are for. `packaging/publish` signs them and
adds them to a repository. Both say what they need if you run them without anything else.

## Installing apps

Open an app file in your file manager, or press **Install…** in the panel. In a terminal:

```sh
apklander install some-app.apk another-app.xapk
```

Installing a newer version of an app updates it and keeps its data. Only install apps from sources you trust, because
APKLander doesn't check them.

### App stores

The panel's page **App stores** downloads and installs these, and so does `apklander add`:

| Name | What it is |
|---|---|
| `aurora-store` | [Aurora Store](https://auroraoss.com), an app store with the apps from Google Play. Choose "Anonymous" when it asks for an account |
| `microg` | [microG](https://microg.org), a free replacement for the Google services that many apps need |
| `google-play` | Google's own Play Store and services, in place of microG. Not free software |

Aurora Store and microG come from F-Droid and microG's own server, and APKLander checks that they are signed by their
makers. For Google Play, Waydroid replaces Android with a version that has it, which is a download of about 1.2 GB.
Your apps and their data stay, but close until it's done. microG is removed, because only one of the two can work.

Google only lets you sign in to the Play Store after you have registered your Android with it once. The panel has a
button for that, which copies the number that Google asks for and opens [its website](https://www.google.com/android/uncertified).
In a terminal, `apklander google-id` prints the number. It can take some minutes until signing in works.

The stores offer apps for PCs and for ARM processors. If an app has a version for PCs, you get that one, because it runs
without the translator. Otherwise you get the one for ARM.

Good to know:

- Google doesn't support Aurora Store. It can stop working for a while when Google changes something, and some people
  report that accounts were blocked after using them with it.
- For messages from an app's servers, open microG and turn on "Google device registration" and "Cloud Messaging". They
  only arrive while an Android app is open.
- Apps that insist on a certified phone, such as many banking apps, won't work. That probably goes for all three.
- To update Aurora Store or microG, press **Update** in the panel or run `apklander add` again. Google Play updates
  itself.

## NixOS

Add the flake and its module to your configuration:

```nix
{
  inputs.apklander.url = "github:drazere/APKLander";

  outputs = { nixpkgs, apklander, ... }: {
    nixosConfigurations.my-computer = nixpkgs.lib.nixosSystem {
      modules = [
        ./configuration.nix
        apklander.nixosModules.default
      ];
    };
  };
}
```

Then turn it on. This also sets up Waydroid and downloads Android if that wasn't done before:

```nix
{
  programs.apklander = {
    enable = true;

    # Everything below is optional.
    autoStart = true;           # false: Android starts with the first app or the panel
    armTranslator = "libndk";   # null: no ARM apps. Needs allowUnfree, because it belongs to Google
    settingsPanel = true;
    downloadAndroid = true;     # false: press "Download Android" in the panel when you want it
    googlePlay = false;         # true: download Android with Google's Play Store. Only for the first download

    # Whatever is set here can't be changed in the panel. Everything else can.
    settings = {
      appearance.dark_mode = "on";
      devices.location = false;
      performance.cores = 4;
      hibernation.sleep_after = "never";   # keep Android awake for messages. Or minutes without an app
      hibernation.sleep_on_battery = true; # but sleep on battery power
      apps."org.videolan.vlc".internet = false;
      apps."com.example.game".notifications = false;
    };
  };
}
```

`nixos-rebuild` checks the settings, so a typo is an error there. Updates and changes to the ARM translator restart
Android. Turning APKLander off keeps your Android apps and their data. If you still use Waydroid without it, leave the
module in place, because it then removes APKLander's files from Android.

Building it from source downloads parts of the Android SDK, which has
[its own license](https://developer.android.com/studio/terms).

## Trying it from source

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

`apklander sleep`, `apklander hibernate` and `apklander stop` have Android sleep, hibernate or stop right away. You can
put them on a key of your desktop, for example.

`apklander memory` lists the running apps with what each of them uses. `apklander kill org.videolan.vlc` ends one, and
`apklander kill --unused` all that have no window and play nothing, except for Android's own.

`apklander config` lists all settings and changes them. They are in `~/.config/apklander/config.toml`, which can
also be edited by hand. Changes apply right away:

```toml
[appearance]
dark_mode = "desktop"
system_apps = true          # show Android's own apps in the app menu

[devices]
camera = false

[performance]
cores = 4
video = "1080p"             # or "1440p" or "2160p", from the next start of Android on
save_memory = "light"       # or "off", "moderate" or "heavy". With heavy, closed apps may get no messages

[hibernation]
sleep_after = 1             # minutes without an app or music until Android sleeps. "never": stay awake for messages
sleep_on_battery = false    # true: sleep right away while the computer runs on its battery
after = 10                  # minutes of sleep until Android's memory moves to swap, or "never"
stop_after = "never"        # or minutes of sleep until Android stops completely

[apps."org.videolan.vlc"]
internet = false
notifications = false

[apps."com.google.android.projection.gearhead"]
enabled = false             # Android Auto never runs. What Android needs to work can't be turned off
```

Settings in `/etc/apklander/config.toml` apply to everyone on the computer and can't be changed by them.

| Folder | What it holds |
|---|---|
| `crates/apklander` | The daemon and the command line |
| `crates/virtual-input` | A virtual mouse and keyboard for tests |
| `bridge` | The part that runs inside Android |
| `docs/protocol.md` | How the daemon and the bridge talk to each other |
| `panel` | The settings panel |
| `setup` | What puts the bridge into Waydroid, as root |
| `data` | Service files |
| `packaging` | Recipes for packages on Arch, Debian, Ubuntu and Fedora |
| `nix` | The Nix packages, the NixOS module and a test of it in a virtual machine |
| `tests/app` | Small Android apps for testing how apps are installed |
| `probes` | Early experiments |

## Troubleshooting

### Apps have no internet

If Android isn't connected, APKLander's settings and `apklander status` say so. The usual reason is a firewall on this
computer that doesn't let Android ask for a network address. The following lets Android through, and opens nothing to
other computers. Android notices it within about two minutes.

With `ufw`:

```bash
sudo ufw allow in on waydroid0 to any port 67 proto udp
sudo ufw allow in on waydroid0 to any port 53
sudo ufw route allow in on waydroid0
```

With `firewalld`, except on Fedora, where Waydroid does it by itself:

```bash
sudo firewall-cmd --permanent --zone=trusted --add-interface=waydroid0
sudo firewall-cmd --reload
```

### Videos stop playing after a while

A video stays still and has no sound, often after you pause and play it or open another one, and only restarting Android
helps. This is a [known problem in Waydroid](https://github.com/waydroid/waydroid/issues/2071). Android numbers everything
it starts, and its sound and video services stop working once these numbers go above 65535. That can take a day, or less
than 20 minutes. A [fix for Waydroid](https://github.com/waydroid/waydroid/pull/2485) has been proposed.

Restarting Android helps until the numbers are that high again. It closes all Android apps:

```bash
apklander stop
```

To keep the numbers low, open an app again and then run this. It lasts until Android stops, so it's needed after each
start of Android. Before Linux 6.14, it changes the limit for the whole computer, until that restarts.

```bash
sudo nsenter -t "$(sudo lxc-info -P /var/lib/waydroid/lxc -n waydroid -pH)" -p -- sh -c 'echo 32768 > /proc/sys/kernel/pid_max'
```

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

The Android robot is reproduced or modified from work created and shared by Google and used according to terms
described in the [Creative Commons 3.0 Attribution License](https://creativecommons.org/licenses/by/3.0/).
