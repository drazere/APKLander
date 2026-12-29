// SPDX-License-Identifier: GPL-3.0-or-later
//! The messages between the daemon and the Android bridge. Described in docs/protocol.md.

use std::{os::fd::OwnedFd, time::Duration};

use crate::{
    Result,
    media::{Control, Cover, Player},
    notifications::{Effect, Kind, Notification, Picture, Urgency},
    window::{Buffer, BufferId, KeyAction, Plane, TouchPhase, WindowId},
};

pub const VERSION: u32 = 14;

/// A generous limit for one message. File descriptors don't count.
pub const MAX_MESSAGE: usize = 4096;
pub const MAX_PLANES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DisplaySize {
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
}

/// Identifies the answer to a request.
pub type RequestId = u32;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AppAction {
    Stop,
    ClearData,
    Uninstall,
}

/// What APKLander can download by itself, because it opens the way to other apps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Extra {
    AuroraStore,
    MicroG,
    /// Not an app, but another version of Android. The daemon takes care of it, and the bridge only helps to remove it.
    GooglePlay,
}

impl Extra {
    pub const ALL: [Self; 3] = [Self::AuroraStore, Self::MicroG, Self::GooglePlay];

    pub fn name(self) -> &'static str {
        match self {
            Self::AuroraStore => "aurora-store",
            Self::MicroG => "microg",
            Self::GooglePlay => "google-play",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|extra| extra.name() == name)
    }
}

/// What happened to the clipboard.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Clipboard {
    Text,
    /// A password, for example.
    Secret,
    Cleared,
}

/// How Android is connected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connected {
    ToInternet,
    WithoutAddress,
    OnlyToComputer,
}

/// Which kind of Google's services Android has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Google {
    None,
    MicroG,
    Play,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToBridge<'a> {
    Hello {
        version: u32,
    },
    Open {
        window: WindowId,
        size: DisplaySize,
        /// The app opens as if this notification was clicked.
        clicked: Option<Click>,
        package: &'a str,
    },
    Resize {
        window: WindowId,
        size: DisplaySize,
    },
    Close {
        window: WindowId,
    },
    Release {
        window: WindowId,
        buffer: BufferId,
    },
    Touch {
        window: WindowId,
        phase: TouchPhase,
        id: u32,
        x: f32,
        y: f32,
    },
    Hover {
        window: WindowId,
        inside: bool,
        x: f32,
        y: f32,
    },
    Scroll {
        window: WindowId,
        x: f32,
        y: f32,
        horizontal: f32,
        vertical: f32,
    },
    Key {
        window: WindowId,
        action: KeyAction,
        keycode: u32,
        meta: u32,
    },
    /// Type something that no key types on a US keyboard.
    Character {
        window: WindowId,
        character: char,
    },
    /// The text is attached, if there is one.
    Clipboard(Clipboard),
    RightClick {
        window: WindowId,
        /// As the button of a mouse. Otherwise as a finger that is held down.
        mouse: bool,
        pressed: bool,
        x: f32,
        y: f32,
    },
    Focus {
        window: WindowId,
    },
    Set {
        request: RequestId,
        key: &'a str,
        value: &'a str,
    },
    App {
        request: RequestId,
        action: AppAction,
        package: &'a str,
    },
    /// Describe an app file, and maybe install it. Needs the open file to be sent along.
    File {
        request: RequestId,
        install: bool,
    },
    /// Download and install the newest version, or remove it.
    Extra {
        request: RequestId,
        extra: Extra,
        add: bool,
    },
    GoogleId {
        request: RequestId,
    },
    /// If it opens a screen, that is in the window.
    Click {
        request: RequestId,
        click: Click,
        window: Option<WindowId>,
        /// Empty unless the button takes one.
        reply: &'a str,
    },
    /// The user has dismissed a notification.
    Dismiss {
        notification: u32,
    },
    /// Control what an app plays.
    Control {
        package: &'a str,
        control: Control,
    },
}

/// A click on a notification. Its buttons count from 1, and 0 is the notification itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Click {
    pub notification: u32,
    pub button: u32,
}

/// What an app file contains. All of it comes from the file, so none of it is trusted.
#[derive(Debug, Clone, PartialEq)]
pub struct AppFile {
    pub package: String,
    pub name: String,
    pub version: String,
    /// Only made for ARM.
    pub arm: bool,
    pub installed: Installed,
}

/// Whether the app in a file is installed already.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Installed {
    No,
    Older,
    Same,
    Newer,
}

#[derive(Debug)]
pub enum FromBridge {
    Hello {
        version: u32,
    },
    Opened {
        window: WindowId,
        label: String,
    },
    NewBuffer {
        window: WindowId,
        id: BufferId,
        buffer: Buffer,
    },
    Show {
        window: WindowId,
        buffer: BufferId,
    },
    Closed {
        window: WindowId,
    },
    Failed {
        window: WindowId,
        message: String,
    },
    App {
        system: bool,
        package: String,
        /// Android's name for the kind of processor that the app is made for, or empty if it runs on any.
        abi: String,
        label: String,
        icon: OwnedFd,
    },
    AppsListed,
    /// Everything that is installed, in a file. See `packages::parse`.
    Packages(OwnedFd),
    /// Has the answer, if it's a request that asks something.
    Done {
        request: RequestId,
        result: std::result::Result<String, String>,
    },
    File {
        request: RequestId,
        file: AppFile,
        icon: OwnedFd,
    },
    Progress {
        request: RequestId,
        percent: u32,
    },
    Google(Google),
    Connected(Connected),
    Notification(Notification),
    /// The app has removed it, or it was clicked.
    NotificationGone {
        id: u32,
    },
    /// An app plays something or has paused it.
    Player(Player, Cover),
    PlayerGone {
        package: String,
    },
    /// Something was copied in Android. `None` if its clipboard was cleared.
    Copied(Option<Copied>),
}

/// Text from an app, in a file.
#[derive(Debug)]
pub struct Copied {
    pub text: OwnedFd,
    pub secret: bool,
}

impl ToBridge<'_> {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Writer(Vec::with_capacity(64));
        match *self {
            Self::Hello { version } => out.u32(1).u32(version),
            Self::Open { window, size, clicked, package } => {
                let Click { notification, button } = clicked.unwrap_or(Click { notification: 0, button: 0 });
                out.u32(2).u32(window).size(size).u32(notification).u32(button).text(package)
            }
            Self::Resize { window, size } => out.u32(3).u32(window).size(size),
            Self::Close { window } => out.u32(4).u32(window),
            Self::Release { window, buffer } => out.u32(5).u32(window).u64(buffer),
            Self::Touch { window, phase, id, x, y } => {
                let phase = match phase {
                    TouchPhase::Down => 0,
                    TouchPhase::Move => 1,
                    TouchPhase::Up => 2,
                    TouchPhase::Cancel => 3,
                };
                out.u32(6).u32(window).u32(phase).u32(id).f32(x).f32(y)
            }
            Self::Hover { window, inside, x, y } => {
                out.u32(7).u32(window).u32(if inside { 0 } else { 1 }).f32(x).f32(y)
            }
            Self::Scroll { window, x, y, horizontal, vertical } => {
                out.u32(8).u32(window).f32(x).f32(y).f32(horizontal).f32(vertical)
            }
            Self::Key { window, action, keycode, meta } => {
                let action = match action {
                    KeyAction::Release => 0,
                    KeyAction::Press => 1,
                    KeyAction::Repeat => 2,
                };
                out.u32(9).u32(window).u32(action).u32(keycode).u32(meta)
            }
            Self::Focus { window } => out.u32(10).u32(window),
            Self::Set { request, key, value } => {
                out.u32(11).u32(request).u32(key.len() as u32).text(key).text(value)
            }
            Self::App { request, action, package } => {
                let action = match action {
                    AppAction::Stop => 0,
                    AppAction::ClearData => 1,
                    AppAction::Uninstall => 2,
                };
                out.u32(12).u32(request).u32(action).text(package)
            }
            Self::File { request, install } => out.u32(13).u32(request).u32(install.into()),
            Self::Extra { request, extra, add } => out.u32(14).u32(request).u32(extra as u32).u32(add.into()),
            Self::GoogleId { request } => out.u32(15).u32(request),
            Self::Character { window, character } => out.u32(16).u32(window).u32(character.into()),
            Self::RightClick { window, mouse, pressed, x, y } => {
                out.u32(17).u32(window).u32(mouse.into()).u32(pressed.into()).f32(x).f32(y)
            }
            Self::Clipboard(clipboard) => out.u32(18).u32(clipboard as u32),
            Self::Click { request, click: Click { notification, button }, window, reply } => {
                out.u32(19).u32(request).u32(notification).u32(button).u32(window.unwrap_or(0)).text(reply)
            }
            Self::Dismiss { notification } => out.u32(20).u32(notification),
            Self::Control { package, control } => {
                let (control, position) = match control {
                    Control::Play => (0, Duration::ZERO),
                    Control::Pause => (1, Duration::ZERO),
                    Control::Stop => (2, Duration::ZERO),
                    Control::Next => (3, Duration::ZERO),
                    Control::Previous => (4, Duration::ZERO),
                    Control::Seek(position) => (5, position),
                };
                out.u32(21).u32(control).u64(position.as_millis() as u64).text(package)
            }
        };
        out.0
    }
}

impl FromBridge {
    pub fn decode(data: &[u8], fds: Vec<OwnedFd>) -> Result<Self> {
        let mut data = Reader(data);
        Ok(match data.u32()? {
            1 => Self::Hello { version: data.u32()? },
            2 => {
                let (window, _display) = (data.u32()?, data.u32()?);
                Self::Opened { window, label: data.text() }
            }
            3 => {
                let (window, id) = (data.u32()?, data.u64()?);
                let (width, height, fourcc) = (data.u32()?, data.u32()?, data.u32()?);
                let (modifier, planes) = (data.u64()?, data.u32()? as usize);
                if planes == 0 || planes > MAX_PLANES || planes != fds.len() {
                    return Err(
                        format!("buffer with {planes} planes and {} file descriptors", fds.len()).into()
                    );
                }
                let planes = fds
                    .into_iter()
                    .map(|fd| Ok(Plane { fd, offset: data.u32()?, stride: data.u32()? }))
                    .collect::<Result<_>>()?;
                Self::NewBuffer { window, id, buffer: Buffer { width, height, fourcc, modifier, planes } }
            }
            4 => Self::Show { window: data.u32()?, buffer: data.u64()? },
            5 => Self::Closed { window: data.u32()? },
            6 => Self::Failed { window: data.u32()?, message: data.text() },
            7 => {
                let system = data.u32()? != 0;
                let package = data.text_with_length()?;
                let abi = data.text_with_length()?;
                let icon = fds.into_iter().next().ok_or("app without an icon")?;
                Self::App { system, package, abi, label: data.text(), icon }
            }
            8 => Self::AppsListed,
            9 => {
                let (request, ok) = (data.u32()?, data.u32()? != 0);
                let text = data.text();
                Self::Done { request, result: if ok { Ok(text) } else { Err(text) } }
            }
            10 => {
                let (request, arm) = (data.u32()?, data.u32()? != 0);
                let installed = match data.u32()? {
                    0 => Installed::No,
                    1 => Installed::Older,
                    2 => Installed::Same,
                    _ => Installed::Newer,
                };
                let (package, version) = (data.text_with_length()?, data.text_with_length()?);
                let icon = fds.into_iter().next().ok_or("app file without an icon")?;
                Self::File {
                    request,
                    file: AppFile { package, name: data.text(), version, arm, installed },
                    icon,
                }
            }
            11 => Self::Progress { request: data.u32()?, percent: data.u32()?.min(100) },
            12 => Self::Google(match data.u32()? {
                0 => Google::None,
                1 => Google::MicroG,
                _ => Google::Play,
            }),
            13 => Self::Copied(match data.u32()? {
                2 => None,
                kind => {
                    let text = fds.into_iter().next().ok_or("copied text without the text")?;
                    Some(Copied { text, secret: kind == 1 })
                }
            }),
            14 => {
                let (id, quiet) = (data.u32()?, data.u32()? != 0);
                let kind = match data.u32()? {
                    1 => Kind::Message,
                    2 => Kind::Email,
                    3 => Kind::Call,
                    _ => Kind::Other,
                };
                let urgency = match data.u32()? {
                    0 => Urgency::Low,
                    1 => Urgency::Normal,
                    _ => Urgency::Critical,
                };
                let click = data.effect()?;
                let (width, height) = (data.u32()?, data.u32()?);
                let picture = fds.into_iter().next().map(|pixels| Picture { width, height, pixels });
                let buttons = (0..data.u32()?)
                    .map(|_| Ok((data.effect()?, data.text_with_length()?)))
                    .collect::<Result<_>>()?;
                let (package, app) = (data.text_with_length()?, data.text_with_length()?);
                let (title, text) = (data.text_with_length()?, data.text());
                Self::Notification(Notification {
                    id,
                    quiet,
                    kind,
                    urgency,
                    click,
                    buttons,
                    package,
                    app,
                    title,
                    text,
                    picture,
                })
            }
            15 => Self::NotificationGone { id: data.u32()? },
            16 => Self::Connected(match data.u32()? {
                0 => Connected::ToInternet,
                1 => Connected::WithoutAddress,
                _ => Connected::OnlyToComputer,
            }),
            17 => {
                let (playing, abilities) = (data.u32()? != 0, data.u32()?);
                let cover = match (data.u32()?, fds.into_iter().next()) {
                    (1, _) => Cover::Same,
                    (2, Some(picture)) => Cover::New(picture),
                    _ => Cover::None,
                };
                let position = Duration::from_millis(data.u64()?);
                let length = Some(Duration::from_millis(data.u64()?)).filter(|length| !length.is_zero());
                let speed = f32::from_le_bytes(data.bytes()?);
                let (package, app) = (data.text_with_length()?, data.text_with_length()?);
                let (title, artist) = (data.text_with_length()?, data.text_with_length()?);
                let player = Player {
                    package,
                    app,
                    playing,
                    can_go_next: abilities & 1 != 0,
                    can_go_previous: abilities & 2 != 0,
                    can_seek: abilities & 4 != 0,
                    position,
                    length,
                    speed,
                    title,
                    artist,
                    album: data.text(),
                };
                Self::Player(player, cover)
            }
            18 => Self::PlayerGone { package: data.text() },
            19 => Self::Packages(fds.into_iter().next().ok_or("list of packages without the list")?),
            other => return Err(format!("unknown message type {other} from the bridge").into()),
        })
    }
}

struct Writer(Vec<u8>);

impl Writer {
    fn u32(&mut self, value: u32) -> &mut Self {
        self.0.extend(value.to_le_bytes());
        self
    }

    fn u64(&mut self, value: u64) -> &mut Self {
        self.0.extend(value.to_le_bytes());
        self
    }

    fn f32(&mut self, value: f32) -> &mut Self {
        self.0.extend(value.to_le_bytes());
        self
    }

    fn size(&mut self, size: DisplaySize) -> &mut Self {
        self.u32(size.width).u32(size.height).u32(size.dpi)
    }

    fn text(&mut self, text: &str) -> &mut Self {
        self.0.extend(text.as_bytes());
        self
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let (bytes, rest) = self.0.split_first_chunk().ok_or("message from the bridge is too short")?;
        self.0 = rest;
        Ok(*bytes)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }

    fn effect(&mut self) -> Result<Effect> {
        Ok(match self.u32()? {
            1 => Effect::OpensScreen,
            2 => Effect::InBackground,
            3 => Effect::TakesReply,
            _ => Effect::None,
        })
    }

    fn text(&mut self) -> String {
        String::from_utf8_lossy(std::mem::take(&mut self.0)).into_owned()
    }

    fn text_with_length(&mut self) -> Result<String> {
        let length = self.u32()? as usize;
        let (text, rest) = self.0.split_at_checked(length).ok_or("text in a message is too short")?;
        self.0 = rest;
        Ok(String::from_utf8_lossy(text).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    fn fd() -> OwnedFd {
        std::fs::File::open("/dev/null").unwrap().into()
    }

    #[test]
    fn encodes_open() {
        let size = DisplaySize { width: 900, height: 1200, dpi: 240 };
        let open = |clicked| ToBridge::Open { window: 7, size, clicked, package: "org.example" }.encode();
        let expected = |click: [u32; 2]| {
            [words(&[2, 7, 900, 1200, 240]), words(&click), b"org.example".to_vec()].concat()
        };
        assert_eq!(open(None), expected([0, 0]));
        assert_eq!(open(Some(Click { notification: 5, button: 1 })), expected([5, 1]));
    }

    #[test]
    fn decodes_a_notification() {
        let text = |text: &str| [words(&[text.len() as u32]), text.as_bytes().to_vec()].concat();
        let start = words(&[14, 5, 1, 1, 2, 1, 0, 0, 1, 3]);
        let texts = [text("Reply"), text("org.example"), text("Chat"), text("Ada"), b"Hi".to_vec()].concat();
        let FromBridge::Notification(new) = FromBridge::decode(&[start, texts].concat(), Vec::new()).unwrap()
        else {
            panic!("wrong message");
        };
        assert_eq!((new.id, new.quiet, new.kind, new.urgency), (5, true, Kind::Message, Urgency::Critical));
        assert_eq!(
            (new.click, new.buttons),
            (Effect::OpensScreen, vec![(Effect::TakesReply, "Reply".into())])
        );
        assert_eq!((new.package, new.app), ("org.example".into(), "Chat".into()));
        assert_eq!((new.title, new.text), ("Ada".into(), "Hi".into()));
        assert!(new.picture.is_none());
    }

    #[test]
    fn decodes_a_player() {
        let text = |text: &str| [words(&[text.len() as u32]), text.as_bytes().to_vec()].concat();
        let start = words(&[17, 1, 5, 2, 1500, 0, 0, 0, 1f32.to_bits()]);
        let texts = [text("org.example"), text("Music"), text("Song"), text(""), b"Album".to_vec()].concat();
        let data = [start, texts].concat();
        let FromBridge::Player(player, Cover::New(_)) = FromBridge::decode(&data, vec![fd()]).unwrap() else {
            panic!("wrong message");
        };
        assert_eq!((player.playing, player.speed, player.length), (true, 1.0, None));
        assert_eq!((player.can_go_next, player.can_go_previous, player.can_seek), (true, false, true));
        assert_eq!(player.position, Duration::from_millis(1500));
        assert_eq!((&*player.title, &*player.artist, &*player.album), ("Song", "", "Album"));
    }

    #[test]
    fn encodes_controls() {
        let control = |control| ToBridge::Control { package: "a.b", control }.encode();
        assert_eq!(control(Control::Next), [words(&[21, 3, 0, 0]), b"a.b".to_vec()].concat());
        let seek = control(Control::Seek(Duration::from_secs(2)));
        assert_eq!(seek, [words(&[21, 5, 2000, 0]), b"a.b".to_vec()].concat());
    }

    #[test]
    fn encodes_64_bit_buffer_ids() {
        let message = ToBridge::Release { window: 1, buffer: 0x0000_0002_0000_0003 };
        assert_eq!(message.encode(), words(&[5, 1, 3, 2]));
    }

    #[test]
    fn decodes_a_buffer_with_two_planes() {
        let data = words(&[3, 1, 9, 8, 640, 480, 0x3432_4241, 2, 0x0100_0000, 2, 0, 2560, 4096, 64]);
        let FromBridge::NewBuffer { window, id, buffer } =
            FromBridge::decode(&data, vec![fd(), fd()]).unwrap()
        else {
            panic!("wrong message");
        };
        assert_eq!((window, id), (1, 8 << 32 | 9));
        assert_eq!((buffer.width, buffer.height, buffer.modifier), (640, 480, 0x0100_0000_0000_0002));
        let planes: Vec<_> = buffer.planes.iter().map(|p| (p.offset, p.stride)).collect();
        assert_eq!(planes, [(0, 2560), (4096, 64)]);
    }

    #[test]
    fn encodes_settings() {
        let mut expected = words(&[11, 5, 4]);
        expected.extend(b"zoneUTC");
        assert_eq!(ToBridge::Set { request: 5, key: "zone", value: "UTC" }.encode(), expected);
    }

    #[test]
    fn decodes_an_app() {
        let mut data = words(&[7, 1, 5]);
        data.extend(b"a.b.c");
        data.extend(words(&[3]));
        data.extend("x86Café".as_bytes());
        let FromBridge::App { system, package, abi, label, .. } =
            FromBridge::decode(&data, vec![fd()]).unwrap()
        else {
            panic!("wrong message");
        };
        assert_eq!((system, &*package, &*abi, &*label), (true, "a.b.c", "x86", "Café"));
        assert!(FromBridge::decode(&data, vec![]).is_err());
        assert!(FromBridge::decode(&words(&[7, 0, 5]), vec![fd()]).is_err());
    }

    #[test]
    fn decodes_an_app_file() {
        let mut data = words(&[10, 6, 1, 1, 3]);
        data.extend(b"a.b");
        data.extend(words(&[3]));
        data.extend(b"1.2Chat");
        let FromBridge::File { request, file, .. } = FromBridge::decode(&data, vec![fd()]).unwrap() else {
            panic!("wrong message");
        };
        let expected = AppFile {
            package: "a.b".into(),
            name: "Chat".into(),
            version: "1.2".into(),
            arm: true,
            installed: Installed::Older,
        };
        assert_eq!((request, file), (6, expected));
        assert!(FromBridge::decode(&data, vec![]).is_err());
        assert!(FromBridge::decode(&data[..22], vec![fd()]).is_err());
    }

    #[test]
    fn decodes_how_android_is_connected() {
        let decode = |connected| match FromBridge::decode(&words(&[16, connected]), vec![]) {
            Ok(FromBridge::Connected(connected)) => connected,
            other => panic!("wrong message: {other:?}"),
        };
        let expected = [Connected::ToInternet, Connected::WithoutAddress, Connected::OnlyToComputer];
        assert_eq!([decode(0), decode(1), decode(2)], expected);
    }

    #[test]
    fn copies_text_both_ways() {
        assert_eq!(ToBridge::Clipboard(Clipboard::Secret).encode(), words(&[18, 1]));
        assert_eq!(ToBridge::Clipboard(Clipboard::Cleared).encode(), words(&[18, 2]));
        let decode = |kind, fds| FromBridge::decode(&words(&[13, kind]), fds);
        assert!(matches!(decode(0, vec![fd()]), Ok(FromBridge::Copied(Some(Copied { secret: false, .. })))));
        assert!(matches!(decode(1, vec![fd()]), Ok(FromBridge::Copied(Some(Copied { secret: true, .. })))));
        assert!(matches!(decode(2, vec![]), Ok(FromBridge::Copied(None))));
        assert!(decode(0, vec![]).is_err());
    }

    #[test]
    fn rejects_bad_messages() {
        let missing_fd = words(&[3, 1, 9, 8, 640, 480, 0x3432_4241, 2, 0, 1, 0, 2560]);
        assert!(FromBridge::decode(&missing_fd, vec![]).is_err());
        assert!(FromBridge::decode(&words(&[4, 1, 5]), vec![]).is_err());
        assert!(FromBridge::decode(&words(&[99]), vec![]).is_err());
        assert!(FromBridge::decode(&[], vec![]).is_err());
    }
}
