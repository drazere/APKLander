# Settings and commands

The panel shows all of this too. `apklander config` lists every setting with its value and what it does. To see or change
one of them:

```sh
apklander config devices.camera
apklander config devices.camera off
apklander config apps.org.videolan.vlc.internet off
```

## The file

The settings are in `~/.config/apklander/config.toml`, which can also be edited by hand. Changes apply right away:

```toml
[appearance]
dark_mode = "desktop"
system_apps = true          # show Android's own apps in the app menu

[devices]
camera = false

[performance]
cores = 4
video = "1080p"             # or "1440p" or "2160p", from the next start of Android on
video_on_chip = true        # false: the processor decodes videos, from the next start of Android on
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

Settings in `/etc/apklander/config.toml` apply to everyone on the computer and can't be changed by them. On NixOS, they
come from [the module](nixos.md).

## Sleep

Messages only arrive while Android is awake. It goes through these steps once no app is open and nothing plays, and
opening an app ends all of them:

| Step | What happens | When | Right now |
|---|---|---|---|
| Sleep | Android is paused and takes no processor time | after 1 minute | `apklander sleep` |
| Hibernate | Its memory moves to swap | after 10 more minutes | `apklander hibernate` |
| Stop | Android ends, and the next app starts it again | never, unless you choose a time | `apklander stop` |

`apklander stop` also works while apps are open, and closes them. You can put these commands on a key of your desktop.

## Memory

`apklander memory` lists the running apps with what each of them uses. `apklander kill org.videolan.vlc` ends one, and
`apklander kill --unused` all that have no window and play nothing, except for Android's own. An app you have ended may
get no messages until you open it again.

While Android is awake, APKLander takes back memory every 5 minutes. `performance.save_memory` says how much:

| Level | What it does |
|---|---|
| `off` | Nothing |
| `light` | Forgets files that weren't used for a while. Needs Linux 6.9 or newer. This is the default |
| `moderate` | Also moves apps to swap that were closed for 5 minutes |
| `heavy` | Ends those apps instead, and moves unused parts of Android to swap |

It leaves apps alone that are open, play something or are busy, for example with a download.

## Turning apps off

An app with `enabled = false` never runs, but keeps its data. The panel's page **Turn off apps** lists what came with
Android and has no use on a computer, and can turn all of it off at once. What Android needs to work can't be turned off.
Turn these apps on again before you remove APKLander, because they stay off otherwise.

## Videos

Apps can play VP9 videos in up to `1080p`, `1440p` or `2160p` (4K), which `performance.video` sets. Apps notice a change the
next time Android starts.

With [APKLander's version of Waydroid](../README.md#which-waydroid), the graphics chip decodes them if it can, which takes
little of the processor. Newer chips by Intel and AMD can do it. The processor decodes what the chip can't, and all videos
in HDR. If videos look wrong or don't play, run `apklander config performance.video_on_chip off` and restart Android.

YouTube's own app only goes above 1080p with [APKLander's version of Waydroid](../README.md#which-waydroid). If it was
installed before, delete its data once in the panel, because it remembers what it could play.

## Which Waydroid

`apklander waydroid` says where Android comes from. `apklander waydroid apklander` changes to APKLander's version of
Waydroid, and `apklander waydroid original` to the original. Android starts again for that, and apps and their data stay.
Both have the same Android, so this only downloads 37 MB. If yours is older than the one APKLander's version is for, it's
replaced too, which is a download of up to 1.4 GB.

When there is a newer release of APKLander's version, the panel's page **Waydroid** offers it. So does
`apklander waydroid apklander`.

This isn't in the file with the settings, because everyone on the computer shares Android.

## The app menu

Installed apps are in the desktop's app menu. With `system_apps = true`, so are those that came with Android. Waydroid's
own entries for apps are hidden, because they open Android's whole screen. To get one back, set `NoDisplay=false` in
`~/.local/share/applications/waydroid.NAME.desktop`.
