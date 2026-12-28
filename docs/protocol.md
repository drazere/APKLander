# Bridge protocol, version 2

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
| 2 | Open an app | `window: u32, width: u32, height: u32, dpi: u32, package: str` |
| 3 | Resize | `window: u32, width: u32, height: u32, dpi: u32` |
| 4 | Close | `window: u32` |
| 5 | Buffer is free again | `window: u32, buffer: u64` |
| 6 | Touch | `window: u32, phase: u32 (0 down, 1 move, 2 up, 3 cancel all), id: u32, x: f32, y: f32` |
| 7 | Mouse hover | `window: u32, phase: u32 (0 move, 1 leave), x: f32, y: f32` |
| 8 | Scroll | `window: u32, x: f32, y: f32, horizontal: f32, vertical: f32`, in wheel clicks, positive is right and up |
| 9 | Key | `window: u32, action: u32 (0 release, 1 press, 2 repeat), keycode: u32, meta: u32`, using Android's key codes and meta flags |
| 10 | Window got keyboard focus | `window: u32` |

## Bridge to daemon

| Type | Message | Fields |
|---|---|---|
| 1 | Hello | `version: u32` |
| 2 | App opened | `window: u32, display: u32, label: str` |
| 3 | New buffer | `window: u32, buffer: u64, width: u32, height: u32, fourcc: u32, modifier: u64, planes: u32`, then `offset: u32, stride: u32` for each plane. One dma-buf file descriptor per plane is attached |
| 4 | Show buffer | `window: u32, buffer: u64` |
| 5 | App closed | `window: u32` |
| 6 | App failed to open | `window: u32, message: str` |
| 7 | Installed app | `system: u32 (1 if it came with Android), length: u32, package: str of that length, label: str`. The icon is attached as a file descriptor of a PNG file |
| 8 | All installed apps were sent | |

The bridge sends the list of apps with a launcher icon after connecting, and again in full whenever it changes.

A buffer is announced once and then shown many times. After a resize, the bridge announces new buffers and never shows the
old ones again.
