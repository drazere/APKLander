# APKLander

[![Latest release](https://img.shields.io/github/v/release/drazere/APKLander)](https://github.com/drazere/APKLander/releases/latest)
[![License](https://img.shields.io/github/license/drazere/APKLander)](LICENSE)

Runs Android apps as ordinary windows on Wayland desktops.

![Two Android apps in windows of their own, next to APKLander's settings](docs/screenshot.png)

[Waydroid](https://waydro.id) runs Android on Linux. APKLander builds on it, and gives each app a window of its own instead
of showing Android's home screen. Apps are in your app menu, and use your desktop's notifications, clipboard, keyboard
layout and media keys. Apps made only for ARM phones run too, through a translator.

## Features

**Windows and input**

- Several apps at once, each in a window you can resize, drawn by the GPU without copying frames
- Mouse, touch, scrolling and right click. Escape and the mouse's side button go back
- Your keyboard layout, with accents, the Compose key and other alphabets

**Part of the desktop**

- Notifications with their buttons, and replies on desktops that support them
- Media keys and player controls for music and videos, also after you close the app's window
- Copying text between apps and the desktop, dark mode, and the time zone

**Apps**

- `.apk`, `.xapk`, `.apks` and `.apkm` files install with a double click
- Aurora Store, microG or Google Play, set up from the panel

**Under your control**

- Internet and notifications for each app. Camera, microphone and location for all of them
- Android sleeps when you don't use it, and wakes up when an app opens. You choose how soon
- The memory of each app, with a button to end it, and three levels of taking back memory that Android doesn't use
- Apps that came with Android and have no use on a computer, like Android Auto, can be turned off
- How many CPU cores Android may use, and whether apps may play VP9 videos in up to 4K. Newer graphics chips by Intel and
  AMD decode them
- Android from [APKLander's version of Waydroid](#which-waydroid), which has fixes for sound and videos, or from the original

## Requirements and limits

- A Wayland desktop. X11 doesn't work
- A graphics card that Waydroid supports. NVIDIA's own driver doesn't work
- About 1 GB to download Android, or 1.4 GB with Google Play
- Apps that insist on a certified phone, such as many banking apps, won't work
- With the original Waydroid, YouTube's own app stops at 1080p

**Status:** early development, and actively worked on.

## Install

There are two packages: `apklander`, and `apklander-settings` with the settings panel. The commands below install both.

### Arch

APKLander has a [repository](https://github.com/drazere/apklander-packages) for pacman, so new versions come
with your other updates. The first three commands make pacman trust its key, and the next one adds it:

```sh
curl -O https://drazere.github.io/apklander-packages/apklander.asc
sudo pacman-key --add apklander.asc
sudo pacman-key --lsign-key B6DC29C6D98CEE1205AB1757143355D9F9EA3D96
printf '\n[apklander]\nServer = https://drazere.github.io/apklander-packages/arch/$arch\n' | sudo tee -a /etc/pacman.conf
sudo pacman -Syu apklander-settings
```

### Fedora 45

The same repository has packages for dnf, which also updates them with everything else:

```sh
sudo dnf config-manager addrepo --from-repofile=https://drazere.github.io/apklander-packages/fedora/apklander.repo
sudo dnf install apklander-settings
```

It asks whether to trust the key. The fingerprint has to be `B6DC29C6D98CEE1205AB1757143355D9F9EA3D96`.

### Debian 13

The same repository works with apt. Waydroid is in Debian's
[backports](https://backports.debian.org/Instructions/), so the first command adds those:

```sh
echo 'deb http://deb.debian.org/debian trixie-backports main' | sudo tee /etc/apt/sources.list.d/backports.list
sudo wget -O /etc/apt/sources.list.d/apklander.sources https://drazere.github.io/apklander-packages/deb/apklander.sources
sudo apt update
sudo apt install apklander-settings
```

### Ubuntu 26.04 and 26.10

On 26.04, first add [Waydroid's own repository](https://docs.waydro.id/usage/install-on-desktops). Then run:

```sh
sudo wget -O /etc/apt/sources.list.d/apklander.sources https://drazere.github.io/apklander-packages/deb/apklander.sources
sudo apt update
sudo apt install apklander-settings
```

If you installed the downloaded `.deb` files before, the same commands update them.

### NixOS

APKLander has a flake with a module, which also sets up Waydroid. See [APKLander on NixOS](docs/nixos.md).

## Get started

1. Open **APKLander** from the app menu and press **Download Android…**, or run `apklander download`. That's needed once.
   If you already use Waydroid, APKLander uses the Android you have,
   and adds the translator for ARM apps if there is none. You can [change it](#which-waydroid) to APKLander's version.
2. Open the page **App stores** to add a store, or press **Install…** to install an app file.
3. Open the app from your app menu.

The download includes the translator for ARM apps, which belongs to Google and isn't free software. If the connection
breaks off, it goes on where it stopped. Fedora asks for an administrator's password first.

The same in a terminal:

```sh
apklander download
apklander install some-app.apk
apklander run org.videolan.vlc
apklander status
```

The last one prints `Android is running`. `apklander --help` lists all commands.

Installing a newer version of an app keeps its data. Only install apps from sources you trust, because APKLander doesn't
check them.

To start Android at login, and not with the first app:

```sh
systemctl --user enable apklander
```

## Which Waydroid

Waydroid itself comes from your distribution. You can choose where the Android in it comes from:

| Name | What it is |
|---|---|
| `apklander` | [APKLander's version](https://github.com/drazere/waydroid), which is recommended and the default. The same Android as the original, with fixes that Waydroid doesn't have yet |
| `original` | Android as the Waydroid project makes it |

The fixes are for sound and videos that stop after a while, dots in dark parts of videos, apps that crash when they play a
video, and YouTube's limit of 1080p. The one for sound that stops needs Linux 6.14 or newer. APKLander's version can also
decode VP9 videos, like YouTube's, on the graphics chip. In 4K, that takes a fraction of the work.

If you had Android before APKLander 0.1.5, you still have the original. To change it, or to get a newer release of
APKLander's version, use the panel's page **Waydroid**, or:

```sh
apklander waydroid apklander
```

`apklander waydroid original` changes it back, and `apklander waydroid` says which one you have. Your apps and their data
stay, but close until Android has started again.

## App stores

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
- To update Aurora Store or microG, press **Update** in the panel or run `apklander add` again. Google Play updates
  itself.

## Settings

The panel has all settings. They are also in `~/.config/apklander/config.toml`, and `apklander config` lists and changes
them:

```sh
apklander config devices.camera off
apklander config apps.org.videolan.vlc.internet off
apklander config performance.cores 4
```

[Settings and commands](docs/settings.md) explains the file, sleep, memory and turning apps off.

## Removing APKLander

Turn on the apps again that you have turned off, then remove both packages. Your Android apps and their data stay, for
Waydroid.

The [package repository](https://github.com/drazere/apklander-packages#readme) says how to remove it from your system
too.

## Contributing

Report problems and ask questions in the [issues](https://github.com/drazere/APKLander/issues).
[Building APKLander](docs/building.md) explains how to run it from source and what is in which folder.

## Troubleshooting

If apps don't open or something is missing, this looks for the usual reasons and changes nothing:

```bash
apklander doctor
```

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
than 20 minutes.

[APKLander's version of Waydroid](#which-waydroid) fixes this with Linux 6.14 or newer:

```bash
apklander waydroid apklander
```

With the original or an older Linux, restarting Android helps until the numbers are that high again. It closes all Android
apps:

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
