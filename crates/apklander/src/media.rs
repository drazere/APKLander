// SPDX-License-Identifier: GPL-3.0-or-later
//! Lets the desktop control what Android plays, through the interface that its media keys and players use for all
//! programs (MPRIS). Each app is a player of its own there.

use std::{
    collections::HashMap,
    fs,
    os::fd::OwnedFd,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use zbus::{
    blocking::{Connection, connection},
    fdo, interface,
    object_server::SignalEmitter,
    zvariant::{ObjectPath, Value},
};

use crate::{Result, files, launcher};

const PATH: &str = "/org/mpris/MediaPlayer2";
const CONTROLS: &str = "org.mpris.MediaPlayer2.Player";

/// Bytes of a picture.
const MAX_COVER: u64 = 4 << 20;

/// A position that is off by more than this means that someone has moved it.
const JUMP: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub package: String,
    pub app: String,
    pub playing: bool,
    pub can_go_next: bool,
    pub can_go_previous: bool,
    pub can_seek: bool,
    pub position: Duration,
    pub length: Option<Duration>,
    /// 0 while the position doesn't move, for example because the app is still loading.
    pub speed: f32,
    pub title: String,
    pub artist: String,
    pub album: String,
}

/// The picture that belongs to what is playing.
#[derive(Debug)]
pub enum Cover {
    None,
    /// The one from the last time.
    Same,
    New(OwnedFd),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    Play,
    Pause,
    Stop,
    Next,
    Previous,
    /// From the beginning.
    Seek(Duration),
}

/// What the user wants from a player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Wish {
    /// See the app.
    Open,
    Control(Control),
}

struct State {
    player: Player,
    /// When the position was right.
    at: Instant,
    /// Counts what was played, because the desktop needs a different name for each.
    track: u32,
    cover: Option<PathBuf>,
}

impl State {
    fn position(&self) -> Duration {
        let moved = self.at.elapsed().as_secs_f64() * f64::from(self.player.speed);
        let position = self.player.position.as_secs_f64() + moved;
        let position = Duration::try_from_secs_f64(position).unwrap_or_default();
        self.player.length.map_or(position, |length| position.min(length))
    }

    fn status(&self) -> &'static str {
        if self.player.playing { "Playing" } else { "Paused" }
    }

    fn track_id(&self) -> ObjectPath<'static> {
        ObjectPath::from_string_unchecked(format!("/io/github/drazere/APKLander/track/{}", self.track))
    }

    fn metadata(&self) -> HashMap<&'static str, Value<'static>> {
        let Player { app, title, artist, album, length, .. } = &self.player;
        // Something has to be there, or some desktops show nothing at all.
        let title = if title.is_empty() { app } else { title };
        let mut metadata = HashMap::from([
            ("mpris:trackid", Value::from(self.track_id())),
            ("xesam:title", title.clone().into()),
        ]);
        metadata.extend(length.map(|length| ("mpris:length", micros(length).into())));
        if !artist.is_empty() {
            metadata.insert("xesam:artist", vec![artist.clone()].into());
        }
        if !album.is_empty() {
            metadata.insert("xesam:album", album.clone().into());
        }
        metadata.extend(self.cover.as_ref().map(|cover| ("mpris:artUrl", file_url(cover).into())));
        metadata
    }

    /// Takes over what is new. Returns what the desktop has to hear about, and the position if that has jumped.
    fn update(&mut self, player: Player, cover: Option<PathBuf>) -> (Changes, Option<Duration>) {
        let expected = self.position();
        let old = std::mem::replace(self, Self { player, at: Instant::now(), track: self.track, cover });
        let (before, now) = (&old.player, &self.player);
        if (&before.title, &before.artist, &before.album) != (&now.title, &now.artist, &now.album) {
            self.track += 1;
        }
        let mut changes = Changes::new();
        if before.playing != now.playing {
            changes.insert("PlaybackStatus", self.status().into());
        }
        if self.track != old.track || before.length != now.length || old.cover != self.cover {
            changes.insert("Metadata", self.metadata().into());
        }
        for (name, before, now) in [
            ("CanGoNext", before.can_go_next, now.can_go_next),
            ("CanGoPrevious", before.can_go_previous, now.can_go_previous),
            ("CanSeek", before.can_seek, now.can_seek),
        ] {
            if before != now {
                changes.insert(name, now.into());
            }
        }
        let jump = Some(now.position).filter(|position| position.abs_diff(expected) > JUMP);
        (changes, jump)
    }
}

type Changes = HashMap<&'static str, Value<'static>>;

fn micros(time: Duration) -> i64 {
    time.as_micros().try_into().unwrap_or(i64::MAX)
}

/// The name is ours, but the folder can be anything.
fn file_url(path: &std::path::Path) -> String {
    let mut url = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        if byte.is_ascii_alphanumeric() || b"/._-".contains(&byte) {
            url.push(byte.into());
        } else {
            url += &format!("%{byte:02X}");
        }
    }
    url
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

type Tell = Arc<dyn Fn(String, Wish) + Send + Sync>;

struct Shown {
    connection: Connection,
    state: Arc<Mutex<State>>,
}

pub struct Players {
    covers: PathBuf,
    /// Desktops remember pictures by their name.
    next_cover: u32,
    shown: HashMap<String, Shown>,
    tell: Tell,
}

impl Players {
    pub fn new(tell: impl Fn(String, Wish) + Send + Sync + 'static) -> Result<Self> {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR isn't set")?;
        let covers = PathBuf::from(runtime).join("apklander/covers");
        // The last daemon may have left some.
        let _ = fs::remove_dir_all(&covers);
        fs::create_dir_all(&covers)?;
        Ok(Self { covers, next_cover: 1, shown: HashMap::new(), tell: Arc::new(tell) })
    }

    pub fn is_playing(&self) -> bool {
        self.shown.values().any(|shown| lock(&shown.state).player.playing)
    }

    /// The apps that play something right now.
    pub fn playing(&self) -> impl Iterator<Item = &String> {
        self.shown.iter().filter(|(_, shown)| lock(&shown.state).player.playing).map(|(package, _)| package)
    }

    /// Adds a player or changes it.
    pub fn show(&mut self, player: Player, cover: Cover) -> Result<()> {
        let old = self.shown.get(&player.package).and_then(|shown| lock(&shown.state).cover.clone());
        let cover = match cover {
            Cover::None => None,
            Cover::Same => old.clone(),
            Cover::New(picture) => self.save(&player.package, picture).unwrap_or_else(|error| {
                eprintln!("apklander: {} has an unusable cover: {error}", player.package);
                None
            }),
        };
        let is_unused = |old: &PathBuf| cover.as_ref() != Some(old);
        let unused = old.filter(is_unused);
        if let Some(shown) = self.shown.get(&player.package) {
            let (changes, jump) = lock(&shown.state).update(player, cover);
            shown.announce(changes, jump)?;
        } else {
            let package = player.package.clone();
            let state = State { player, at: Instant::now(), track: 1, cover };
            self.shown.insert(package, Shown::new(state, &self.tell)?);
        }
        // Only now, because the desktop may still have been reading it.
        unused.map(fs::remove_file);
        Ok(())
    }

    fn save(&mut self, package: &str, picture: OwnedFd) -> Result<Option<PathBuf>> {
        let picture = files::read_small(picture, MAX_COVER)?;
        if !picture.starts_with(b"\xff\xd8\xff") {
            return Err("it isn't a JPEG image".into());
        }
        let path = self.covers.join(format!("{package}-{}.jpg", self.next_cover));
        self.next_cover += 1;
        fs::write(&path, picture)?;
        Ok(Some(path))
    }

    pub fn remove(&mut self, package: &str) {
        if let Some(shown) = self.shown.remove(package) {
            lock(&shown.state).cover.take().map(fs::remove_file);
            // It ends in another thread otherwise, after a new player may have wanted the same name.
            let _ = shown.connection.close();
        }
    }

    pub fn remove_all(&mut self) {
        for package in self.shown.keys().cloned().collect::<Vec<_>>() {
            self.remove(&package);
        }
    }
}

impl Shown {
    /// Every player needs a connection of its own, because all of them have to be at the same place in it.
    fn new(state: State, tell: &Tell) -> Result<Self> {
        let Player { package, app, .. } = &state.player;
        let name = format!("org.mpris.MediaPlayer2.apklander.{package}");
        let program = Program { package: package.clone(), app: app.clone(), tell: tell.clone() };
        let state = Arc::new(Mutex::new(state));
        let controls =
            Controls { package: program.package.clone(), state: state.clone(), tell: tell.clone() };
        let connection = connection::Builder::session()?
            .serve_at(PATH, program)?
            .serve_at(PATH, controls)?
            .name(name)?
            .build()?;
        Ok(Self { connection, state })
    }

    fn announce(&self, changes: Changes, jump: Option<Duration>) -> Result<()> {
        if !changes.is_empty() {
            let body = (CONTROLS, changes, [""; 0].as_slice());
            let interface = "org.freedesktop.DBus.Properties";
            self.connection.emit_signal(None::<&str>, PATH, interface, "PropertiesChanged", &body)?;
        }
        if let Some(position) = jump {
            self.connection.emit_signal(None::<&str>, PATH, CONTROLS, "Seeked", &micros(position))?;
        }
        Ok(())
    }
}

struct Program {
    package: String,
    app: String,
    tell: Tell,
}

#[interface(name = "org.mpris.MediaPlayer2")]
impl Program {
    fn raise(&self) {
        (self.tell)(self.package.clone(), Wish::Open);
    }

    fn quit(&self) {}

    #[zbus(property)]
    fn can_quit(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn identity(&self) -> &str {
        &self.app
    }

    #[zbus(property)]
    fn desktop_entry(&self) -> String {
        launcher::app_id(&self.package)
    }

    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }

    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

struct Controls {
    package: String,
    state: Arc<Mutex<State>>,
    tell: Tell,
}

impl Controls {
    fn ask(&self, control: Control) {
        (self.tell)(self.package.clone(), Wish::Control(control));
    }
}

#[interface(name = "org.mpris.MediaPlayer2.Player")]
impl Controls {
    fn play(&self) {
        self.ask(Control::Play);
    }

    fn pause(&self) {
        self.ask(Control::Pause);
    }

    fn play_pause(&self) {
        let is_playing = lock(&self.state).player.playing;
        self.ask(if is_playing { Control::Pause } else { Control::Play });
    }

    fn stop(&self) {
        self.ask(Control::Stop);
    }

    fn next(&self) {
        self.ask(Control::Next);
    }

    fn previous(&self) {
        self.ask(Control::Previous);
    }

    /// The offset is in microseconds, like all times here.
    fn seek(&self, offset: i64) {
        let position = lock(&self.state).position();
        let offset = (offset.is_negative(), Duration::from_micros(offset.unsigned_abs()));
        self.ask(Control::Seek(match offset {
            (true, back) => position.saturating_sub(back),
            (false, forward) => position.saturating_add(forward),
        }));
    }

    fn set_position(&self, track: ObjectPath<'_>, position: i64) {
        // Something else may be playing by now.
        let is_same = lock(&self.state).track_id() == track;
        if let Some(position) = position.try_into().ok().filter(|_| is_same) {
            self.ask(Control::Seek(Duration::from_micros(position)));
        }
    }

    fn open_uri(&self, _uri: &str) -> fdo::Result<()> {
        Err(fdo::Error::NotSupported("apps choose themselves what they play".into()))
    }

    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &'static str {
        lock(&self.state).status()
    }

    #[zbus(property)]
    fn metadata(&self) -> HashMap<&'static str, Value<'static>> {
        lock(&self.state).metadata()
    }

    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        micros(lock(&self.state).position())
    }

    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }

    /// The desktop has its own control for how loud Android is.
    #[zbus(property)]
    fn volume(&self) -> f64 {
        1.0
    }

    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        lock(&self.state).player.can_go_next
    }

    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        lock(&self.state).player.can_go_previous
    }

    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn can_seek(&self) -> bool {
        lock(&self.state).player.can_seek
    }

    #[zbus(property(emits_changed_signal = "const"))]
    fn can_control(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(title: &str, position: u64) -> Player {
        Player {
            package: "org.example.music".into(),
            app: "Music".into(),
            playing: true,
            can_go_next: true,
            can_go_previous: false,
            can_seek: true,
            position: Duration::from_secs(position),
            length: Some(Duration::from_secs(200)),
            speed: 1.0,
            title: title.into(),
            artist: "Ada".into(),
            album: String::new(),
        }
    }

    fn state(position: u64, played_for: u64) -> State {
        let at = Instant::now() - Duration::from_secs(played_for);
        State { player: player("One", position), at, track: 1, cover: None }
    }

    #[test]
    fn the_position_moves_until_the_end() {
        assert_eq!(state(10, 5).position().as_secs(), 15);
        assert_eq!(state(190, 50).position().as_secs(), 200);
        let mut paused = state(10, 5);
        paused.player.speed = 0.0;
        assert_eq!(paused.position().as_secs(), 10);
        // An app can say anything.
        paused.player.speed = f32::NAN;
        assert_eq!(paused.position().as_secs(), 0);
    }

    #[test]
    fn only_changes_are_announced() {
        let mut state = state(10, 5);
        assert_eq!(state.update(player("One", 15), None), (Changes::new(), None));

        let paused = Player { playing: false, speed: 0.0, ..player("One", 15) };
        let (changes, jump) = state.update(paused, None);
        assert_eq!((changes, jump), (HashMap::from([("PlaybackStatus", "Paused".into())]), None));

        let (changes, jump) = state.update(player("Two", 0), None);
        let mut names: Vec<_> = changes.into_keys().collect();
        names.sort();
        assert_eq!((names, jump), (vec!["Metadata", "PlaybackStatus"], Some(Duration::ZERO)));
        assert_eq!(state.track, 2);
    }

    #[test]
    fn describes_what_is_playing() {
        let mut state = state(0, 0);
        state.cover = Some("/covers/a b.jpg".into());
        let metadata = state.metadata();
        assert_eq!(metadata["mpris:length"], Value::from(200_000_000i64));
        assert_eq!(metadata["mpris:artUrl"], Value::from("file:///covers/a%20b.jpg"));
        assert!(!metadata.contains_key("xesam:album"));
        state.player.title.clear();
        assert_eq!(state.metadata()["xesam:title"], Value::from("Music"));
    }
}
