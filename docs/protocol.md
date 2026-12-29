# Bridge protocol, version 14

How the daemon (Linux) and the bridge (Android) talk to each other.

- **Transport:** a Unix `SOCK_SEQPACKET` socket, so one packet is one message. The bridge listens and the daemon
  connects. The bridge only accepts the user who started the Waydroid session, because Android apps could otherwise reach
  the socket and control other apps.
- **Encoding:** little-endian. Each message starts with its type as `u32`, followed by the fields below without padding.
  `str` is UTF-8. Unless a length is given, it's the last field and fills the rest of the packet.
- **Version:** both sides send `Hello` first and disconnect if the versions differ.
- **Windows:** the daemon chooses the `window` number. Positions are in pixels of the app's display.

## Daemon to bridge

| Type | Message | Fields |
|---|---|---|
| 1 | Hello | `version: u32` |
| 2 | Open an app | `window: u32, width: u32, height: u32, dpi: u32, notification: u32, button: u32, package: str`. With a notification, the app opens like after a click on it, see 19. Otherwise that's 0 |
| 3 | Resize | `window: u32, width: u32, height: u32, dpi: u32` |
| 4 | Close | `window: u32` |
| 5 | Buffer is free again | `window: u32, buffer: u64` |
| 6 | Touch | `window: u32, phase: u32 (0 down, 1 move, 2 up, 3 cancel all), id: u32, x: f32, y: f32` |
| 7 | Mouse hover | `window: u32, phase: u32 (0 move, 1 leave), x: f32, y: f32` |
| 8 | Scroll | `window: u32, x: f32, y: f32, horizontal: f32, vertical: f32`, in wheel clicks, positive is right and up |
| 9 | Key | `window: u32, action: u32 (0 release, 1 press, 2 repeat), keycode: u32, meta: u32`, using Android's key codes and meta flags |
| 10 | Window got keyboard focus | `window: u32` |
| 11 | Change a setting | `request: u32, length: u32, name: str of that length, value: str` |
| 12 | Do something with an app | `request: u32, action: u32 (0 stop, 1 clear data, 2 uninstall), package: str` |
| 13 | Read an app file | `request: u32, install: u32 (1 to install it as well)`. The open file is attached as a file descriptor |
| 14 | Add or remove an extra | `request: u32, extra: u32 (0 Aurora Store, 1 microG, 2 Google Play), add: u32 (0 to uninstall it)`. Google Play is part of another version of Android, so the bridge only gets the request to remove it, and then removes the updates of Google's apps |
| 15 | Ask for the number that Google knows this Android by | `request: u32` |
| 16 | Type a character | `window: u32, character: u32`, a Unicode code point |
| 17 | Right click | `window: u32, mouse: u32 (1 as the button of a mouse, 0 as a finger that is held down), pressed: u32, x: f32, y: f32` |
| 18 | Something was copied on the desktop | `kind: u32 (0 text, 1 a secret such as a password, 2 nothing, because the clipboard was cleared)`. The text is attached as a file descriptor |
| 19 | A notification was clicked | `request: u32, notification: u32, button: u32 (0 for the notification itself, or which of its buttons, from 1), window: u32 (where the screen opens, or 0), reply: str` |
| 20 | A notification was dismissed | `notification: u32` |
| 21 | Control what an app plays | `control: u32 (0 play, 1 pause, 2 stop, 3 next, 4 previous, 5 go to a position), position: u64, package: str`. The position is in milliseconds and only used by 5 |

## Bridge to daemon

| Type | Message | Fields |
|---|---|---|
| 1 | Hello | `version: u32` |
| 2 | App opened | `window: u32, display: u32, label: str` |
| 3 | New buffer | `window: u32, buffer: u64, width: u32, height: u32, fourcc: u32, modifier: u64, planes: u32`, then `offset: u32, stride: u32` for each plane. One dma-buf file descriptor per plane is attached |
| 4 | Show buffer | `window: u32, buffer: u64` |
| 5 | App closed | `window: u32` |
| 6 | App failed to open, or can't be shown. The daemon closes the window | `window: u32, message: str` |
| 7 | Installed app | `system: u32 (1 if it came with Android)`, then package and ABI, each as `length: u32, str of that length`, then `label: str`. The ABI is Android's name for the kind of processor the app is made for, or empty if it runs on any. The icon is attached as a file descriptor of a PNG file |
| 8 | All installed apps were sent | |
| 9 | Finished a request | `request: u32, ok: u32, message: str`. The message says what went wrong. For 15, it's the number if nothing did |
| 10 | What is in an app file | `request: u32, arm: u32 (1 if it needs the ARM translator), installed: u32 (0 no, 1 an older version, 2 this version, 3 a newer one)`, then package and version, each as `length: u32, str of that length`, then `label: str`. The icon is attached as in 7 |
| 11 | Progress of an installation | `request: u32, percent: u32`, of copying the app to Android, or of downloading an extra |
| 12 | Google's services | `kind: u32 (0 none, 1 microG, 2 Google's own)`. Sent before 8 |
| 13 | An app copied something | Like 18 in the other direction. It's sent when the clipboard was cleared even if copied text isn't shared, because Android does that by itself after an hour |
| 14 | New or changed notification | `notification: u32, quiet: u32 (1 if it isn't news), kind: u32 (0 other, 1 message, 2 email, 3 call), urgency: u32 (0 low, 1 normal, 2 critical), click: u32, width: u32, height: u32, buttons: u32`, then `click: u32, length: u32, label: str of that length` for each button, then package, name of the app and title, each as `length: u32, str of that length`, then `text: str`. `click` says what happens then: 0 nothing, 1 a screen opens, 2 something in the background, 3 the button takes a reply. If there is a picture, it's attached as a file descriptor, as RGBA without padding |
| 15 | A notification is gone | `notification: u32`. Not sent if the daemon has dismissed it |
| 16 | How Android is connected | `connected: u32 (0 to the internet, 1 without a network address, 2 with an address but without the internet)`. Sent after connecting and whenever it changes, but anything other than 0 only once it has lasted for 20 seconds |
| 17 | An app plays something or has paused it | `playing: u32, abilities: u32 (1 next, 2 previous, 4 go to a position, added up), cover: u32 (0 none, 1 the last one, 2 a new one), position: u64, length: u64 (0 if it isn't known), speed: f32 (0 while it doesn't move)`, then package, name of the app, title and artist, each as `length: u32, str of that length`, then `album: str`. Times are in milliseconds. A new cover is attached as a file descriptor of a JPEG file |
| 18 | An app has nothing to play anymore | `package: str` |
| 19 | Everything that is installed | A text file is attached as a file descriptor. It has a line for each package with its user ID, flags (1 if it came with Android, 2 if it has a screen to open, added up), package and name, separated by tabs. Sent between 7 and 8. Leaves out what Android itself or its settings have turned off |

The bridge sends the list of apps with a launcher icon after connecting, and again in full whenever it changes.

Android only knows the US keyboard layout, so the daemon works out what each key means with the desktop's layout.
Characters that are on a US keyboard are sent as the key presses that type them there, and all others with message 16.
APKLander's keyboard app, which the bridge turns on the first time, types those.

The bridge gives each notification a number. It leaves out those that Android has about itself, those that only say what
an app is doing right now, and summaries of a group. Android only lets few programs open an app's screen from its
notification, so the bridge registers itself as the app of a companion device, like a watch, which doesn't exist.

The desktop gets one player for each app, for what the app offers to headphones and lock screens on a phone. Android stays
awake while one of them plays. The bridge sends all of them after connecting, and again whenever something changes.

An app file is an `.apk`, or a ZIP file with the parts of one app: `.xapk`, `.apks` or `.apkm`. The bridge answers with
message 10, then 11 while it installs the app, and always ends with 9. It reads one file at a time.

Extras are apps that the bridge downloads by itself from their makers. It only accepts files that are signed with the
certificate it knows, does nothing if the newest version is installed already, and gives new apps the permissions they
need. It answers with 11 and ends with 9, after it has sent the changed list of apps.

| Setting | Values |
|---|---|
| `dark_mode`, `icon_badge`, `microphone`, `camera`, `location`, `clipboard` (whether to send what apps copy), `notifications` (whether to send them), `notification_sounds` (whether Android plays them) | `true` or `false` |
| `text_size` | A number, where `1` is normal |
| `sleep_after` | Minutes without an app until the bridge lets Waydroid freeze Android, where `0` is a few seconds, or `never` |
| `timezone` | A name like `Europe/Berlin` |
| `offline_apps` | Package names separated by spaces, or `*` for all apps |
| `muted_apps` | Package names separated by spaces. The bridge dismisses their notifications right away |
| `disabled_apps` | Package names separated by spaces. The bridge turns them off, and those on again that it has turned off before |
| `cores` | How many CPU cores ARM apps are told about, or `0` for the real number. Only root on the host can really limit them |

A buffer is announced once and then shown many times. After a resize, the bridge announces new buffers and never shows the
old ones again.
