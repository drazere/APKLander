// SPDX-License-Identifier: GPL-3.0-or-later
//! The background service: connects apps inside Android with windows on the desktop.

use std::{
    collections::HashMap,
    error::Error,
    hash::{BuildHasher, RandomState},
    os::fd::{AsFd, OwnedFd},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

use rustix::fs::inotify;

use crate::{
    Result,
    android::{self, Found, NOT_DOWNLOADED, Outcome},
    bridge::Bridge,
    config::{
        self, CLIPBOARD, CORES, Config, DARK_MODE, FIXED, HIBERNATE_AFTER, NOTIFICATIONS, RIGHT_CLICK,
        SAVE_MEMORY, SETTINGS, SLEEP_AFTER, SLEEP_ON_BATTERY, STOP_AFTER, SYSTEM_APPS, VIDEO, VIDEO_ON_CHIP,
        Value,
    },
    dbus::{self, AppInfo, Command, Commands, DescribedFile, Reply, Rest, Status, Work},
    desktop::{self, Setting},
    files,
    hibernation::{Hibernation, Step, Times},
    keys,
    launcher::{self, Launcher},
    media::{Control, Players, Wish},
    notifications::{Effect, Notification, Notifier, Reaction},
    packages::{self, Known, Package},
    protocol::{
        AppAction, AppFile, Click, Clipboard, Connected, Copied, DisplaySize, Extra, FromBridge, Google,
        RequestId, ToBridge, VERSION,
    },
    shrink::{self, Level, Shrinker},
    waydroid::{self, Downloaded, Limit, Version},
    wayland::Wayland,
    window::{Backend, Clip, Event, Key, KeyAction, Style, TouchPhase, WindowId},
};

const BUTTON_LEFT: u32 = 0x110;
const BUTTON_RIGHT: u32 = 0x111;
const BUTTON_SIDE: u32 = 0x113;
const BUTTON_BACK: u32 = 0x116;

/// The mouse acts as this finger. Real fingers are counted from 0.
const MOUSE_FINGER: u32 = 1000;

/// Resizing makes an app lay itself out again, so it isn't done more often than this.
const RESIZE_INTERVAL: Duration = Duration::from_millis(80);

/// How long the desktop may take to decide on a window's size. It never does for a window that opens hidden.
const PLACE_TIMEOUT: Duration = Duration::from_millis(200);

/// How often to make sure that Android isn't frozen while an app is opening.
const UNFREEZE_INTERVAL: Duration = Duration::from_millis(250);

/// How long to wait for more work before Android is frozen again, if it was only woken up to change something.
const REFREEZE_DELAY: Duration = Duration::from_secs(2);

/// How often to look whether the computer uses its battery. Not every desktop has a service that tells.
const BATTERY_INTERVAL: Duration = Duration::from_secs(30);

/// The longest text that is taken from Android's clipboard, in bytes.
const MAX_COPIED: u64 = 4 << 20;

/// The longest list of installed packages, in bytes.
const MAX_PACKAGES: u64 = 1 << 20;

const DOWNLOADING: &str =
    "Android is being downloaded, which can take some minutes. Try again when that's done";

const AURORA_STORE: &str = "com.aurora.store";

/// Android's density at a scale of 1.
const BASE_DPI: f64 = 160.0;

enum Android {
    NotDownloaded,
    /// The text says what went wrong, if anything did.
    Stopped(Option<String>),
    /// Another thread is starting it or looking for the bridge.
    Starting,
    /// It's being downloaded, or replaced with another version. Nothing may start it until then.
    Downloading,
    Running(Bridge),
}

struct Daemon {
    backend: Box<dyn Backend>,
    android: Android,
    commands: Commands,
    launcher: Launcher,
    config: Config,
    config_changes: OwnedFd,
    /// Unknown until the desktop has answered.
    desktop_is_dark: Option<bool>,
    /// How the desktop wants them.
    title_bars: Style,
    /// What Android's settings were last set to.
    applied: HashMap<&'static str, String>,
    /// Everything that is installed. Empty until Android has said it.
    packages: Arc<Vec<Package>>,
    limiter: mpsc::Sender<(Limit, Option<Reply<()>>)>,
    /// What to do as soon as Android runs.
    waiting: Vec<Work>,
    /// Unknown until Android has said it.
    google: Option<Google>,
    connected: Connected,
    /// Set while Android is being replaced with another version, until that one runs.
    replacement: Option<Replacement>,
    requests: HashMap<RequestId, Request>,
    next_request: RequestId,
    /// Set while Android is only awake for us. The time of the last sign of work.
    woken_for_work: Option<Instant>,
    apps: HashMap<WindowId, App>,
    next_window: WindowId,
    /// The window that had the keyboard last.
    focused: Option<WindowId>,
    /// What both clipboards have in common, as a hash, so that passwords don't stay in memory. `None` if that's unknown.
    clipboard: Option<u64>,
    hasher: RandomState,
    unfrozen_at: Instant,
    hibernation: Hibernation,
    shrinker: Shrinker,
    /// Whether taking memory back has failed before, so that the log says it only once.
    cannot_shrink: Arc<AtomicBool>,
    /// As of the last look at it. Only known while a setting depends on it.
    on_battery: bool,
    battery_checked: Option<Instant>,
    /// What apps play.
    players: Players,
    notifier: Notifier,
    /// Those of apps that still exist in Android, by the bridge's numbers.
    notifications: HashMap<u32, Notified>,
    /// Android plays the sounds of notifications if the desktop can't.
    desktop_has_sound: bool,
}

/// What a click on a notification does.
struct Notified {
    package: String,
    click: Effect,
    buttons: Vec<Effect>,
}

/// Something Android was asked to do and hasn't answered yet.
enum Request {
    Setting(&'static str),
    Click,
    App(Reply<()>),
    GoogleId(Reply<String>),
    File {
        /// Set once Android has read the file.
        described: Option<DescribedFile>,
        reply: Reply<DescribedFile>,
    },
    Extra {
        extra: Extra,
        add: bool,
        started: bool,
        reply: Reply<()>,
    },
}

struct Replacement {
    change: Change,
    wanted: Downloaded,
    reply: Reply<()>,
}

/// Why Android is downloaded.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    /// There is none yet.
    First,
    /// To add Google's apps, or to remove them.
    GooglePlay,
    /// To change between APKLander's version of Waydroid and the original.
    Version,
}

impl Change {
    fn name(self) -> &'static str {
        match self {
            Self::First => "android",
            Self::GooglePlay => Extra::GooglePlay.name(),
            Self::Version => "waydroid",
        }
    }
}

/// Tells whoever asked for it that Android can't do it.
fn give_up(work: Work, problem: &str) {
    match work {
        Work::File { reply, .. } => drop(reply.try_send(Err(problem.into()))),
        Work::Extra { reply, .. } => drop(reply.try_send(Err(problem.into()))),
        Work::Version { reply, .. } => drop(reply.try_send(Err(problem.into()))),
    }
}

struct App {
    package: String,
    /// Opens the app like a click on this notification does.
    clicked: Option<Click>,
    /// Answers the `Open` command. Used once.
    reply: Option<Reply<()>>,
    /// From the desktop, to give the window the focus once it's visible.
    token: Option<String>,
    /// The app has drawn something.
    shown: bool,
    placement: Placement,
    /// What the window needs, and what Android was last told.
    size: Option<DisplaySize>,
    sent_size: Option<DisplaySize>,
    resized_at: Instant,
    pointer: (f32, f32),
    mouse_down: bool,
    /// Set while the right button is down, to whether Android was told that it's a mouse button.
    right_click: Option<bool>,
}

/// An app only opens once its window has the right size. Many have to start their screen again when that changes, and
/// some even crash.
enum Placement {
    Unknown,
    /// The desktop was asked at this time.
    Asked(Instant),
    Done,
}

/// Runs until the desktop goes away. Android can stop and start again in the meantime.
pub fn run() -> Result<()> {
    let backend = Box::new(Wayland::connect()?);
    let config = Config::load()?;
    report_problems(&config);
    let config_changes = watch_config()?;
    let launcher = Launcher::new(config.is_on(SYSTEM_APPS))?;
    // Last, because this tells systemd that nothing went wrong.
    let commands = dbus::serve()?;
    let queue = commands.queue();
    desktop::watch(move |setting| {
        queue.push(Command::Desktop(setting));
    });
    let queue = commands.queue();
    let notifier = Notifier::start(move |reaction| {
        queue.push(Command::Notification(reaction));
    });
    let queue = commands.queue();
    let players = Players::new(move |package, wish| {
        queue.push(Command::Media { package, wish });
    })?;
    println!("apklander: ready");
    let mut daemon = Daemon {
        backend,
        android: Android::Stopped(None),
        commands,
        launcher,
        config,
        config_changes,
        desktop_is_dark: None,
        title_bars: Style::default(),
        applied: HashMap::new(),
        packages: Arc::default(),
        limiter: waydroid::limiter(),
        waiting: Vec::new(),
        google: None,
        connected: Connected::ToInternet,
        replacement: None,
        requests: HashMap::new(),
        next_request: 1,
        woken_for_work: None,
        apps: HashMap::new(),
        next_window: 1,
        focused: None,
        clipboard: None,
        hasher: RandomState::new(),
        unfrozen_at: Instant::now(),
        hibernation: Hibernation::default(),
        shrinker: Shrinker::default(),
        cannot_shrink: Arc::default(),
        on_battery: false,
        battery_checked: None,
        players,
        notifier,
        notifications: HashMap::new(),
        desktop_has_sound: false,
    };
    daemon.start_android();
    daemon.run()
}

/// Becomes readable when a settings file may have changed.
fn watch_config() -> Result<OwnedFd> {
    let path = config::path()?;
    let folder = path.parent().ok_or("the settings file has no folder")?;
    std::fs::create_dir_all(folder)?;
    let changes = inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK)?;
    inotify::add_watch(&changes, folder, CONFIG_EVENTS)?;
    watch_fixed_config(&changes);
    Ok(changes)
}

/// Most programs replace files instead of writing to them, so their folders are watched.
const CONFIG_EVENTS: inotify::WatchFlags =
    inotify::WatchFlags::CLOSE_WRITE.union(inotify::WatchFlags::MOVED_TO).union(inotify::WatchFlags::DELETE);

/// The folder may not exist yet. On NixOS it stays the same, but leads through a link in /etc that is replaced.
fn watch_fixed_config(changes: &OwnedFd) {
    let folder = Path::new(FIXED).parent();
    let _ = inotify::add_watch(changes, "/etc", inotify::WatchFlags::MOVED_TO | inotify::WatchFlags::CREATE);
    let _ = folder.map(|folder| inotify::add_watch(changes, folder, CONFIG_EVENTS));
}

fn report_problems(config: &Config) {
    for problem in config.problems() {
        eprintln!("apklander: {problem}");
    }
}

fn send(bridge: &Bridge, message: &ToBridge) {
    if let Err(error) = bridge.send(message) {
        // If the connection is gone, receiving notices that too, and deals with it.
        eprintln!("apklander: {error}");
    }
}

fn unfreeze() {
    if let Err(error) = waydroid::unfreeze() {
        eprintln!("apklander: {error}");
    }
}

impl Daemon {
    fn run(mut self) -> Result<()> {
        loop {
            let timeouts = [
                self.send_sizes(),
                self.keep_unfrozen(),
                self.watch_battery(),
                self.refreeze(),
                self.hibernate(),
                self.shrink(),
            ];
            let timeout = timeouts.into_iter().flatten().min();
            let mut others = vec![self.commands.as_fd(), self.config_changes.as_fd()];
            if let Android::Running(bridge) = &self.android {
                others.push(bridge.as_fd());
            }
            let ready = self.backend.wait(&others, timeout)?;
            for event in self.backend.take_events() {
                self.window_event(event);
            }
            if ready.get(2) == Some(&true) {
                self.receive();
            }
            if ready[0] {
                for command in self.commands.take() {
                    self.command(command);
                }
            }
            if ready[1] {
                // What changed doesn't matter, because only two files are of interest.
                while rustix::io::read(&self.config_changes, &mut [0; 4096]).is_ok() {}
                watch_fixed_config(&self.config_changes);
                self.reload_config();
            }
        }
    }

    fn start_android(&mut self) {
        if matches!(self.android, Android::Stopped(_) | Android::NotDownloaded) {
            self.set_android(Android::Starting);
            android::find(true, self.commands.queue());
        }
    }

    fn set_android(&mut self, android: Android) {
        if let Android::Stopped(Some(problem)) = &android {
            eprintln!("apklander: {problem}");
        }
        self.android = android;
        self.commands.announce("StatusChanged");
    }

    /// Why apps have no internet, or nothing if that's all right.
    fn network_problem(&self) -> &'static str {
        match self.connected {
            // Someone wants it like that.
            _ if !self.config.is_on("network.internet") => "",
            Connected::ToInternet => "",
            Connected::WithoutAddress => {
                "Apps have no internet, because Android gets no network address from this computer"
            }
            Connected::OnlyToComputer => "Apps have no internet. Android is only connected to this computer",
        }
    }

    fn is_running(&self) -> bool {
        matches!(self.android, Android::Running(_))
    }

    /// The search for Android has ended.
    fn android_found(&mut self, outcome: Outcome) {
        // The search began before the download, and will be repeated after it.
        if self.replacement.is_some() && matches!(self.android, Android::Downloading) {
            return;
        }
        match outcome {
            Outcome::Found(Found { bridge, was_frozen }) => {
                self.set_android(Android::Running(bridge));
                self.woken_for_work = was_frozen.then(Instant::now);
                self.applied.clear();
                self.clipboard = None;
                self.apply_settings();
                self.limit_cores(None);
                for work in std::mem::take(&mut self.waiting) {
                    self.work(work);
                }
            }
            // It was stopped on purpose, but someone has asked for something since.
            Outcome::Stopped if !self.apps.is_empty() || !self.waiting.is_empty() => {
                self.set_android(Android::Stopped(None));
                self.start_android();
            }
            Outcome::Stopped => self.set_android(Android::Stopped(None)),
            Outcome::NotDownloaded => {
                self.give_all_up(NOT_DOWNLOADED);
                self.set_android(Android::NotDownloaded);
            }
            Outcome::Downloading => {
                self.give_all_up(DOWNLOADING);
                self.set_android(Android::Downloading);
            }
            Outcome::Failed(problem) => {
                // The other Waydroid may be what helps.
                let changes: Vec<Work> =
                    self.waiting.extract_if(.., |work| matches!(work, Work::Version { .. })).collect();
                self.give_all_up(&problem);
                self.set_android(Android::Stopped(Some(problem)));
                for work in changes {
                    self.work(work);
                }
            }
        }
    }

    fn give_all_up(&mut self, problem: &str) {
        for work in std::mem::take(&mut self.waiting) {
            give_up(work, problem);
        }
        self.end_all(problem);
    }

    fn download_android(&mut self, wanted: Downloaded, reply: Reply<()>) {
        match self.android {
            Android::Downloading => drop(reply.try_send(Err(DOWNLOADING.into()))),
            Android::NotDownloaded if waydroid::is_downloading() => {
                // This waits for the end of it.
                self.start_android();
                drop(reply.try_send(Err(DOWNLOADING.into())))
            }
            Android::NotDownloaded => self.fetch_android(Change::First, wanted, reply),
            // This can be the first thing that anyone asks for.
            Android::Stopped(_) | Android::Starting if !waydroid::is_downloaded() => {
                self.fetch_android(Change::First, wanted, reply)
            }
            _ => drop(reply.try_send(Err("Android is already downloaded".into()))),
        }
    }

    /// Android has stopped, or only the bridge has. Android starts that again by itself.
    fn android_lost(&mut self, error: &dyn Error) {
        eprintln!("apklander: {error}");
        self.end_all("Android has stopped");
        self.set_android(Android::Starting);
        android::find(false, self.commands.queue());
    }

    /// Ends everything that the bridge was needed for, and tells whoever is waiting for it.
    fn end_all(&mut self, reason: &str) {
        for window in self.apps.keys().copied().collect::<Vec<_>>() {
            self.reply(window, Err(reason.into()));
            self.close(window);
        }
        for (_, request) in self.requests.drain() {
            match request {
                Request::App(reply) => drop(reply.try_send(Err(reason.into()))),
                Request::GoogleId(reply) => drop(reply.try_send(Err(reason.into()))),
                Request::File { reply, .. } => drop(reply.try_send(Err(reason.into()))),
                Request::Extra { reply, .. } => drop(reply.try_send(Err(reason.into()))),
                Request::Setting(_) | Request::Click => {}
            }
        }
        if let Some(Replacement { reply, .. }) = self.replacement.take() {
            let _ = reply.try_send(Err(reason.into()));
        }
        // Nothing in Android would hear about clicks on them anymore.
        self.notifications.clear();
        self.notifier.remove_all();
        self.players.remove_all();
        self.woken_for_work = None;
        self.google = None;
        self.connected = Connected::ToInternet;
        self.commands.announce("ExtrasChanged");
    }

    /// Changes between APKLander's version of Waydroid and the original. Android doesn't have to run for that, because
    /// it may be that it can't.
    fn change_version(&mut self, version: Version, reply: Reply<()>) {
        let answer = match (&self.android, waydroid::downloaded(), waydroid::check_replaceable()) {
            (Android::Downloading, ..) => Err(DOWNLOADING.into()),
            (_, None, _) => Err(NOT_DOWNLOADED.into()),
            (_, Some(downloaded), _) if downloaded.version == version && !waydroid::has_old_fixes() => Ok(()),
            (_, _, Err(problem)) => Err(problem.to_string()),
            // Another thread is busy with it, and would start it again in the middle of this.
            (Android::Starting, ..) => {
                self.waiting.push(Work::Version { version, reply });
                return self.commands.announce("StatusChanged");
            }
            (_, Some(downloaded), Ok(())) => {
                return self.fetch_android(Change::Version, Downloaded { version, ..downloaded }, reply);
            }
        };
        let _ = reply.try_send(answer);
    }

    /// Changes between the Android with Google's apps and the one without them, if that's possible.
    fn change_google_play(&mut self, add: bool, reply: Reply<()>) {
        let extra = Extra::GooglePlay;
        match (self.google, waydroid::check_google_replaceable()) {
            // Android has only just started and will tell soon.
            (None, _) => self.waiting.push(Work::Extra { extra, add, reply }),
            (Some(google), _) if (google == Google::Play) == add => drop(reply.try_send(Ok(()))),
            (_, Err(problem)) => drop(reply.try_send(Err(problem.to_string()))),
            // Android itself removes microG when it finds Google's own services.
            (_, Ok(())) if add => self.replace_google(true, reply),
            // The bridge has to clean up first. `Done` goes on with it.
            (_, Ok(())) => {
                let request = self.request(Request::Extra { extra, add, started: false, reply });
                self.send(&ToBridge::Extra { request, extra, add });
                self.commands.announce("ExtrasChanged");
            }
        }
    }

    /// Both are there from either Waydroid, so that one stays.
    fn replace_google(&mut self, google: bool, reply: Reply<()>) {
        let version = waydroid::downloaded().map_or(Version::Original, |downloaded| downloaded.version);
        self.fetch_android(Change::GooglePlay, Downloaded { version, google }, reply);
    }

    /// Downloads Android, either for the first time or to replace it with another one.
    fn fetch_android(&mut self, change: Change, wanted: Downloaded, reply: Reply<()>) {
        self.end_all("Android is being replaced");
        self.replacement = Some(Replacement { change, wanted, reply });
        self.set_android(Android::Downloading);
        let queue = self.commands.queue();
        std::thread::spawn(move || {
            let on_progress = |download| {
                queue.push(Command::Progress { download, is_ours: true });
            };
            let result = match change {
                Change::First => waydroid::download_android(wanted, on_progress),
                Change::GooglePlay | Change::Version => waydroid::replace_android(wanted, on_progress),
            };
            queue.push(Command::Replaced(result.map_err(|error| error.to_string())));
        });
    }

    fn android_replaced(&mut self, result: std::result::Result<(), String>) {
        if let Err(problem) = result
            && let Some(Replacement { reply, .. }) = self.replacement.take()
        {
            let _ = reply.try_send(Err(problem));
        }
        self.set_android(Android::Stopped(None));
        self.start_android();
        self.commands.announce("ExtrasChanged");
    }

    /// Android has said which kind of Google's services it has.
    fn google_known(&mut self, google: Google) {
        self.google = Some(google);
        if let Some(Replacement { wanted, reply, .. }) = self.replacement.take() {
            let is_done = (google == Google::Play) == wanted.google;
            let _ = reply.try_send(is_done.then_some(()).ok_or("Android is still the same version".into()));
            self.commands.announce("StatusChanged");
        }
        for work in std::mem::take(&mut self.waiting) {
            self.work(work);
        }
    }

    fn receive(&mut self) {
        while let Android::Running(bridge) = &self.android {
            match bridge.receive() {
                Ok(Some(message)) => self.bridge_message(message),
                Ok(None) => return,
                Err(error) => self.android_lost(&*error),
            }
        }
    }

    /// Does nothing while Android isn't running.
    fn send(&self, message: &ToBridge) {
        if let Android::Running(bridge) = &self.android {
            send(bridge, message);
        }
    }

    fn command(&mut self, command: Command) {
        // Whoever asked may have stopped waiting, so failing to answer is fine.
        match command {
            Command::Open { package, token, reply } => {
                self.open(package, token, None, Some(reply));
                // The time zone may have changed since the last time.
                self.apply_settings();
            }
            Command::Work(work) if self.is_running() => self.work(work),
            Command::Work(Work::Version { version, reply }) => self.change_version(version, reply),
            Command::Work(Work::Extra { extra: Extra::GooglePlay, add: true, reply })
                if matches!(self.android, Android::NotDownloaded) =>
            {
                self.download_android(Downloaded { version: Version::Apklander, google: true }, reply)
            }
            Command::Work(work) => {
                self.waiting.push(work);
                self.start_android();
                self.commands.announce("ExtrasChanged");
            }
            Command::Extras { reply } => {
                let _ = reply.try_send(Ok(Extra::ALL.map(|extra| (extra, self.extra_state(extra))).into()));
            }
            Command::GoogleId { reply } => {
                if self.google == Some(Google::Play) {
                    let request = self.request(Request::GoogleId(reply));
                    self.send(&ToBridge::GoogleId { request });
                } else {
                    let _ = reply.try_send(Err("Android isn't running with Google Play".into()));
                }
            }
            Command::Progress { download, is_ours } => {
                // Both may be watching the same one.
                if is_ours == self.replacement.is_some() {
                    let change =
                        self.replacement.as_ref().map_or(Change::First, |replacement| replacement.change);
                    let percent = (download.done * 100 / download.total) as u32;
                    self.commands.install_progress(change.name(), percent);
                    self.commands.download_progress(download);
                }
            }
            Command::Download { version, google, reply } => {
                self.download_android(Downloaded { version, google }, reply)
            }
            Command::Downloaded => {
                // Our own download also ends in this, but starts Android by itself.
                if self.replacement.is_none() && matches!(self.android, Android::Downloading) {
                    self.set_android(Android::Stopped(None));
                }
                self.start_android();
            }
            Command::Replaced(result) => self.android_replaced(result),
            Command::StartAndroid => self.start_android(),
            Command::Rest { how, reply } => self.rest(how, reply),
            Command::Status { reply } => {
                let (android, problem) = match &self.android {
                    Android::NotDownloaded => ("missing", NOT_DOWNLOADED.into()),
                    Android::Stopped(problem) => ("stopped", problem.clone().unwrap_or_default()),
                    Android::Starting => ("starting", String::new()),
                    Android::Downloading => ("downloading", String::new()),
                    Android::Running(_) => ("running", self.network_problem().into()),
                };
                let changing = self.changing().map_or("", Change::name);
                let _ = reply.try_send(Ok(Status { android, problem, changing }));
            }
            Command::Fixed { reply } => {
                let _ = reply.try_send(Ok(self.config.fixed()));
            }
            Command::Settings { reply } => {
                let get = |key| self.config.get(key).ok().map(|value| (key, value));
                let _ = reply.try_send(Ok(SETTINGS.iter().filter_map(|setting| get(setting.key)).collect()));
            }
            Command::Set { key, value, reply } => {
                let result = self.set(&key, &value).map_err(|error| error.to_string());
                self.apply_settings();
                if key == CORES && result.is_ok() {
                    self.limit_cores(Some(reply));
                } else if (key == VIDEO || key == VIDEO_ON_CHIP) && result.is_ok() {
                    self.limit_video(Some(reply));
                } else {
                    let _ = reply.try_send(result);
                }
            }
            Command::Apps { reply } => {
                let info = |app: launcher::App| AppInfo {
                    is_open: self.apps.values().any(|open| open.package == app.package),
                    internet: self.config.is_on(&format!("apps.{}.internet", app.package)),
                    notifications: self.config.is_on(&format!("apps.{}.notifications", app.package)),
                    app,
                };
                let _ = reply.try_send(Ok(self.launcher.apps().map(info).collect()));
            }
            Command::Packages { reply } => {
                let is_on = |package: &str| self.config.is_on(&format!("apps.{package}.enabled"));
                let packages =
                    self.packages.iter().map(|package| (package.clone(), is_on(&package.package))).collect();
                let _ = reply.try_send(Ok(packages));
            }
            Command::SetEnabled { packages, enabled, reply } => {
                let set = |package| self.set(&format!("apps.{package}.enabled"), &Value::Switch(enabled));
                let result = packages.iter().try_for_each(set).map_err(|error| error.to_string());
                self.apply_settings();
                let _ = reply.try_send(result);
            }
            Command::Known { reply } => {
                let _ = reply.try_send(Ok(self.known()));
            }
            Command::ShowInMenu { package, shown, reply } => {
                let _ =
                    reply.try_send(self.launcher.show(&package, shown).map_err(|error| error.to_string()));
                self.commands.announce("AppsChanged");
            }
            Command::App { package, action, reply } => self.act_on_app(&package, action, reply),
            Command::Desktop(setting) => {
                match setting {
                    Setting::Dark(dark) => self.desktop_is_dark = Some(dark),
                    Setting::Buttons(buttons) => self.title_bars.buttons = Some(buttons),
                    Setting::Font(font) => self.title_bars.font = Some(font),
                }
                self.apply_settings();
            }
            Command::Notification(reaction) => self.notification_used(reaction),
            Command::Media { package, wish: Wish::Open } => self.open(package, None, None, None),
            Command::Media { package, wish: Wish::Control(control) } => self.control(&package, control),
            Command::Android(outcome) => self.android_found(outcome),
        }
    }

    fn set(&mut self, key: &str, value: &Value) -> Result<()> {
        if let Some(package) = key.strip_prefix("apps.").and_then(|rest| rest.strip_suffix(".enabled"))
            && *value == Value::Switch(false)
            && !self.can_turn_off(package)
        {
            return Err(format!(
                "{package} can't be turned off, because Android needs it or it isn't installed"
            )
            .into());
        }
        // The file may have been edited just now.
        self.config = Config::load()?;
        self.config.set(key, value)?;
        self.commands.announce(if key.starts_with("apps.") { "AppsChanged" } else { "SettingsChanged" });
        self.update_menu();
        Ok(())
    }

    fn can_turn_off(&self, package: &str) -> bool {
        self.packages.iter().any(|known| known.package == package && known.group().is_some())
    }

    fn update_menu(&mut self) {
        match self.launcher.show_system(self.config.is_on(SYSTEM_APPS)) {
            Ok(true) => self.commands.announce("AppsChanged"),
            Ok(false) => {}
            Err(error) => eprintln!("apklander: can't change the app menu: {error}"),
        }
    }

    fn reload_config(&mut self) {
        match Config::load() {
            Ok(config) if config == self.config => return,
            Ok(config) => self.config = config,
            // Someone may be in the middle of editing it. The last good settings stay.
            Err(error) => return eprintln!("apklander: {error}"),
        }
        report_problems(&self.config);
        self.commands.announce("SettingsChanged");
        self.commands.announce("AppsChanged");
        self.update_menu();
        self.apply_settings();
        self.limit_cores(None);
        self.limit_video(None);
    }

    /// How many CPU cores Android may use. 0 if that isn't limited.
    fn wanted_cores(&self) -> usize {
        match self.config.get(CORES) {
            Ok(Value::Number(number)) if (number as usize) < waydroid::cores() => number as usize,
            _ => 0,
        }
    }

    /// The limit is gone each time Android stops. The bridge separately tells apps how many cores there are.
    fn limit_cores(&self, reply: Option<Reply<()>>) {
        if self.is_running() {
            let _ = self.limiter.send((Limit::Cores(self.wanted_cores()), reply));
        } else if let Some(reply) = reply {
            let _ = reply.try_send(Ok(()));
        }
    }

    fn limit_video(&self, reply: Option<Reply<()>>) {
        let _ = self.limiter.send((Limit::Video(self.config.videos()), reply));
    }

    /// Whether apps are dark. Unknown until the desktop has answered.
    fn is_dark(&self) -> Option<bool> {
        match self.config.get(DARK_MODE).map(|value| value.to_string()).unwrap_or_default().as_str() {
            "desktop" => self.desktop_is_dark,
            other => Some(other == "on"),
        }
    }

    /// What Android's settings should be.
    fn wanted_settings(&self) -> Vec<(&'static str, String)> {
        let text = |key| self.config.get(key).map(|value| value.to_string()).unwrap_or_default();
        let time_zone = match text("appearance.timezone") {
            zone if zone == "host" => desktop::time_zone(),
            zone => zone,
        };
        let without = |setting| self.config.apps_without(setting).collect::<Vec<_>>().join(" ");
        let offline = if self.config.is_on("network.internet") { without("internet") } else { "*".into() };
        // Nothing is sent until the desktop has answered.
        let dark = self.is_dark().map(|dark| ("dark_mode", dark.to_string()));
        let others = [
            ("text_size", text("appearance.text_size")),
            ("timezone", time_zone),
            ("icon_badge", text("appearance.icon_badge")),
            ("microphone", text("devices.microphone")),
            ("camera", text("devices.camera")),
            ("location", text("devices.location")),
            ("cores", self.wanted_cores().to_string()),
            ("clipboard", self.shares_clipboard("from_apps").to_string()),
            ("offline_apps", offline),
            ("muted_apps", without("notifications")),
            ("notification_sounds", (!self.desktop_has_sound).to_string()),
            ("notifications", self.config.is_on(NOTIFICATIONS).to_string()),
            ("sleep_after", self.sleep_after().map_or("never".into(), |minutes| minutes.to_string())),
        ];
        // Anyone can write anything into the file, but Android has to keep working. Until the packages are known, nothing
        // is sent, because that would turn all of them on.
        let off =
            || self.config.apps_without("enabled").filter(|app| self.can_turn_off(app)).collect::<Vec<_>>();
        let disabled = (!self.packages.is_empty()).then(|| ("disabled_apps", off().join(" ")));
        dark.into_iter().chain(others).chain(disabled).collect()
    }

    /// Minutes, or `None` for never.
    fn minutes(&self, key: &str) -> Option<u64> {
        match self.config.get(key) {
            Ok(Value::Number(minutes)) => Some(minutes as u64),
            _ => None,
        }
    }

    /// How many minutes without an app Android sleeps. It stays awake if this is `None`, so that messages arrive.
    fn sleep_after(&self) -> Option<u64> {
        let hurries = self.on_battery && self.config.is_on(SLEEP_ON_BATTERY);
        if hurries { Some(0) } else { self.minutes(SLEEP_AFTER) }
    }

    fn shares_clipboard(&self, direction: &str) -> bool {
        matches!(self.config.get(CLIPBOARD), Ok(Value::Text(shared)) if shared == "both" || shared == direction)
    }

    /// Something was copied on the desktop, or its clipboard was only read again.
    fn copied_on_desktop(&mut self, clip: Option<Clip>) {
        let new = clip.as_ref().map(|clip| self.hasher.hash_one(clip));
        if new == self.clipboard {
            return;
        }
        let Android::Running(bridge) = &self.android else {
            return;
        };
        self.clipboard = new;
        let Some(Clip { text, secret }) = clip else {
            return send(bridge, &ToBridge::Clipboard(Clipboard::Cleared));
        };
        let message = ToBridge::Clipboard(if secret { Clipboard::Secret } else { Clipboard::Text });
        let sent = files::in_memory(text.as_bytes())
            .map_err(Into::into)
            .and_then(|text| bridge.send_with_file(&message, text.as_fd()));
        if let Err(error) = sent {
            eprintln!("apklander: can't copy to Android: {error}");
        }
    }

    fn copied_in_android(&mut self, copied: Option<Copied>) {
        // What the desktop has can be sent again now, even if it's the same as before.
        self.clipboard = None;
        let Some(Copied { text, secret }) = copied.filter(|_| self.shares_clipboard("from_apps")) else {
            return;
        };
        match files::read_small(text, MAX_COPIED) {
            Ok(text) => {
                let clip = Clip { text: String::from_utf8_lossy(&text).into_owned(), secret };
                self.clipboard = Some(self.hasher.hash_one(&clip));
                self.backend.copy(clip);
            }
            Err(error) => eprintln!("apklander: can't copy from Android: {error}"),
        }
    }

    /// Tells Android about settings that changed.
    fn apply_settings(&mut self) {
        self.backend.watch_clipboard(self.shares_clipboard("to_apps"));
        self.title_bars.dark = self.is_dark().unwrap_or(false);
        self.backend.set_style(self.title_bars.clone());
        if !self.is_running() {
            return;
        }
        for (key, value) in self.wanted_settings() {
            if self.applied.get(key) == Some(&value) {
                continue;
            }
            let request = self.request(Request::Setting(key));
            self.send(&ToBridge::Set { request, key, value: &value });
            self.applied.insert(key, value);
        }
    }

    fn act_on_app(&mut self, package: &str, action: AppAction, reply: Reply<()>) {
        if !self.is_running() {
            self.start_android();
            let _ = reply.try_send(Err("Android is still starting. Try again in a moment".into()));
            return;
        }
        // Not everything that runs has an icon.
        let can_stop = action == AppAction::Stop && self.can_turn_off(package);
        if !self.launcher.has(package) && !can_stop {
            let is_known = self.packages.iter().any(|known| known.package == package);
            let reason = if is_known { "is needed by Android" } else { "isn't installed" };
            let _ = reply.try_send(Err(format!("{package} {reason}")));
            return;
        }
        let request = self.request(Request::App(reply));
        self.send(&ToBridge::App { request, action, package });
    }

    fn work(&mut self, work: Work) {
        match work {
            Work::File { file, install, reply } => {
                let request = self.request(Request::File { described: None, reply });
                if let Android::Running(bridge) = &self.android
                    && let Err(error) =
                        bridge.send_with_file(&ToBridge::File { request, install }, file.as_fd())
                {
                    eprintln!("apklander: {error}");
                }
            }
            Work::Extra { extra, reply, .. } if self.is_changing(extra) => {
                let _ = reply.try_send(Err("This is being done already".into()));
            }
            Work::Extra { extra: Extra::GooglePlay, add, reply } => self.change_google_play(add, reply),
            Work::Extra { extra, add, reply } => {
                let request = self.request(Request::Extra { extra, add, started: false, reply });
                self.send(&ToBridge::Extra { request, extra, add });
                self.commands.announce("ExtrasChanged");
            }
            Work::Version { version, reply } => self.change_version(version, reply),
        }
    }

    /// Why Android is being downloaded or replaced, until the new one runs.
    fn changing(&self) -> Option<Change> {
        let is_waiting = || self.waiting.iter().any(|work| matches!(work, Work::Version { .. }));
        match &self.replacement {
            Some(replacement) => Some(replacement.change),
            // Something else on this computer does it.
            None if matches!(self.android, Android::Downloading) => Some(Change::First),
            None => is_waiting().then_some(Change::Version),
        }
    }

    fn is_changing(&self, extra: Extra) -> bool {
        self.requests
            .values()
            .any(|request| matches!(request, Request::Extra { extra: e, .. } if *e == extra))
    }

    fn extra_state(&self, extra: Extra) -> &'static str {
        let is_adding =
            |request: &Request| matches!(request, Request::Extra { extra: e, add: true, .. } if *e == extra);
        let is_waiting = |work: &Work| matches!(work, Work::Extra { extra: e, add: true, .. } if *e == extra);
        let installed = match extra {
            Extra::AuroraStore => Some(self.launcher.has(AURORA_STORE)),
            Extra::MicroG => self.google.map(|google| google == Google::MicroG),
            Extra::GooglePlay => self.google.map(|google| google == Google::Play),
        };
        let concerns = |replacement: &&Replacement| {
            extra == Extra::GooglePlay
                && match replacement.change {
                    Change::First => replacement.wanted.google,
                    Change::GooglePlay => true,
                    Change::Version => false,
                }
        };
        let replacement = self.replacement.as_ref().filter(concerns);
        let is_removing = match replacement {
            Some(replacement) => !replacement.wanted.google,
            None => extra == Extra::GooglePlay && self.is_changing(extra),
        };
        match installed {
            _ if is_removing => "removing",
            _ if replacement.is_some() => "adding",
            _ if self.requests.values().any(is_adding) || self.waiting.iter().any(is_waiting) => "adding",
            _ if self.google.is_none() => "unknown",
            Some(true) => "installed",
            _ => "missing",
        }
    }

    /// Prepares for asking Android to do something, which needs it to be awake.
    fn request(&mut self, request: Request) -> RequestId {
        if self.woken_for_work.is_some() || (self.apps.is_empty() && waydroid::is_frozen().unwrap_or(false)) {
            unfreeze();
            self.woken_for_work = Some(Instant::now());
        }
        let id = self.next_request;
        self.next_request = self.next_request.wrapping_add(1);
        self.requests.insert(id, request);
        id
    }

    /// Freezes Android again if it was only woken up for a request. Returns when to call this again.
    fn refreeze(&mut self) -> Option<Duration> {
        let last_work = self.woken_for_work?;
        if !self.apps.is_empty() || self.players.is_playing() || self.sleep_after().is_none() {
            // From here on the bridge decides.
            self.woken_for_work = None;
            return None;
        }
        let wait = REFREEZE_DELAY.saturating_sub(last_work.elapsed());
        if !self.requests.is_empty() || !wait.is_zero() {
            return Some(wait.max(UNFREEZE_INTERVAL));
        }
        self.woken_for_work = None;
        if let Err(error) = waydroid::freeze() {
            eprintln!("apklander: {error}");
        }
        None
    }

    /// Takes less of the computer the longer nobody needs Android. Returns when to call this again.
    fn hibernate(&mut self) -> Option<Duration> {
        let minutes = |key| self.minutes(key).map(|minutes| Duration::from_secs(minutes * 60));
        let (is_asleep, times) = if self.is_running() && self.apps.is_empty() {
            let times = Times { free_memory: minutes(HIBERNATE_AFTER), stop: minutes(STOP_AFTER) };
            (waydroid::measure().is_some_and(|usage| usage.is_frozen), times)
        } else {
            (false, Times::default())
        };
        let (step, wait) = self.hibernation.next(is_asleep, times, Instant::now());
        let Some(step) = step else {
            return wait;
        };
        std::thread::spawn(move || {
            let result = match step {
                Step::FreeMemory => waydroid::free_memory(false),
                Step::Stop => waydroid::stop(),
            };
            if let Err(error) = result {
                eprintln!("apklander: {error}");
            }
        });
        wait
    }

    fn known(&self) -> Known {
        let open = self.apps.values().map(|app| &app.package);
        let in_use = open.chain(self.players.playing()).cloned().collect();
        Known { packages: self.packages.clone(), in_use }
    }

    /// Takes back memory that nobody needs while Android is awake. Returns when to call this again.
    fn shrink(&mut self) -> Option<Duration> {
        let level = self.config.get(SAVE_MEMORY).map_or(Level::Off, |level| Level::new(&level.to_string()));
        if level == Level::Off || !self.is_running() {
            self.shrinker = Shrinker::default();
            return None;
        }
        let now = Instant::now();
        let wait = self.shrinker.wait(now);
        if !wait.is_zero() {
            return Some(wait);
        }
        // While it sleeps, all of its memory can move, and `hibernate` does that.
        let is_asleep = waydroid::measure().is_none_or(|usage| usage.is_frozen);
        let plan = self.shrinker.next(level, &packages::running(&self.known()), now);
        if let Some(plan) = plan.filter(|_| !is_asleep) {
            for package in plan.end {
                let (reply, _) = async_channel::bounded(1);
                self.act_on_app(&package, AppAction::Stop, reply);
            }
            let has_failed = self.cannot_shrink.clone();
            std::thread::spawn(move || {
                let result = waydroid::shrink(&shrink::instance(&plan.swap));
                let failed_before = has_failed.swap(result.is_err(), Ordering::Relaxed);
                if let Err(error) = result
                    && !failed_before
                {
                    eprintln!("apklander: {error}");
                }
            });
        }
        Some(self.shrinker.wait(now))
    }

    /// Lets Android rest now because the user wants that. Opening an app ends it like any other sleep.
    fn rest(&mut self, how: Rest, reply: Reply<()>) {
        let refusal = match &self.android {
            // Someone could have started it without us.
            Android::Stopped(_) if how == Rest::Stop && waydroid::measure().is_some() => "",
            Android::Stopped(_) | Android::NotDownloaded if how == Rest::Stop => {
                return drop(reply.try_send(Ok(())));
            }
            Android::Stopped(_) | Android::NotDownloaded => "Android isn't running",
            Android::Starting => "Android is still starting",
            Android::Downloading => DOWNLOADING,
            Android::Running(_) if how == Rest::Stop => "",
            Android::Running(_) if !self.apps.is_empty() => "Android can't sleep while an app is open",
            Android::Running(_) if self.players.is_playing() => {
                "Android can't sleep while an app plays something"
            }
            Android::Running(_) if !self.requests.is_empty() => {
                "Android is still busy. Try again in a moment"
            }
            Android::Running(_) => "",
        };
        if !refusal.is_empty() {
            return drop(reply.try_send(Err(refusal.into())));
        }
        self.woken_for_work = None;
        std::thread::spawn(move || {
            let sleep = || if waydroid::is_frozen()? { Ok(()) } else { waydroid::freeze() };
            let result = match how {
                Rest::Sleep => sleep(),
                Rest::Hibernate => sleep().and_then(|()| waydroid::free_memory(true)),
                Rest::Stop => waydroid::stop(),
            };
            let _ = reply.try_send(result.map_err(|error| error.to_string()));
        });
    }

    /// Notices when the computer starts or stops using its battery, if that matters. Returns when to call this again.
    fn watch_battery(&mut self) -> Option<Duration> {
        if !self.is_running() || !self.config.is_on(SLEEP_ON_BATTERY) {
            self.battery_checked = None;
            return None;
        }
        let wait = self.battery_checked.map(|time| BATTERY_INTERVAL.saturating_sub(time.elapsed()));
        if let Some(wait) = wait.filter(|wait| !wait.is_zero()) {
            return Some(wait);
        }
        self.battery_checked = Some(Instant::now());
        let before = std::mem::replace(&mut self.on_battery, desktop::on_battery());
        if self.on_battery != before {
            let is_asleep = waydroid::measure().is_some_and(|usage| usage.is_frozen);
            if is_asleep && self.sleep_after().is_some() {
                // Android would only wake up to hear that it may sleep. This looks again later.
                self.on_battery = before;
            } else {
                self.apply_settings();
            }
        }
        Some(BATTERY_INTERVAL)
    }

    fn notify(&mut self, new: Notification) {
        if !launcher::is_package_name(&new.package) {
            return eprintln!("apklander: a notification comes from {:?}, which isn't an app", new.package);
        }
        let notified = Notified {
            package: new.package.clone(),
            click: new.click,
            buttons: new.buttons.iter().map(|(effect, _)| *effect).collect(),
        };
        self.notifications.insert(new.id, notified);
        let icon = self.launcher.has(&new.package).then(|| self.launcher.icon(&new.package));
        self.notifier.show(new, icon);
    }

    /// Does in Android what the user did with a notification on the desktop.
    fn notification_used(&mut self, reaction: Reaction) {
        let (id, button, reply, token) = match reaction {
            Reaction::HasSound(has_sound) => {
                self.desktop_has_sound = has_sound;
                return self.apply_settings();
            }
            Reaction::Dismissed { id } => {
                if self.notifications.remove(&id).is_some() {
                    self.send(&ToBridge::Dismiss { notification: id });
                }
                return;
            }
            Reaction::Clicked { id, button, reply, token } => (id, button, reply, token),
        };
        let Some(Notified { package, click, buttons }) = self.notifications.get(&id) else {
            return;
        };
        let effect = if button == 0 { Some(click) } else { buttons.get(button as usize - 1) };
        let (package, effect) = (package.clone(), effect.copied());
        let click = Click { notification: id, button };
        match effect {
            Some(Effect::OpensScreen) => self.open(package, token, Some(click), None),
            Some(Effect::InBackground | Effect::TakesReply) => {
                self.click(click, None, &reply);
                // The app usually wants to show itself then. Parts of Android have no screen for that.
                if button == 0 && self.launcher.has(&package) {
                    self.open(package, token, None, None);
                }
            }
            Some(Effect::None) | None => {}
        }
    }

    /// Does in an app what the user did with the desktop's controls for it.
    fn control(&mut self, package: &str, control: Control) {
        if self.is_running() && self.apps.is_empty() {
            unfreeze();
            // The bridge keeps it awake for a while, because the app doesn't play right away.
            self.woken_for_work = None;
        }
        self.send(&ToBridge::Control { package, control });
    }

    fn click(&mut self, click: Click, window: Option<WindowId>, reply: &str) {
        let request = self.request(Request::Click);
        self.send(&ToBridge::Click { request, click, window, reply });
    }

    /// Opens an app or brings it to the front, and shows what a clicked notification is about.
    fn open(
        &mut self,
        package: String,
        token: Option<String>,
        clicked: Option<Click>,
        reply: Option<Reply<()>>,
    ) {
        let answer = |result| reply.as_ref().map(|reply| reply.try_send(result));
        if let Some((&window, app)) = self.apps.iter_mut().find(|(_, app)| app.package == package) {
            if app.shown {
                self.backend.activate(window, token.as_deref());
            } else {
                app.token = token;
            }
            answer(Ok(()));
            match clicked {
                // The bridge doesn't know the window yet.
                Some(_) if app.sent_size.is_none() => app.clicked = clicked,
                Some(clicked) => self.click(clicked, Some(window), ""),
                None => {}
            }
            return;
        }
        if !self.config.is_on(&format!("apps.{package}.enabled")) && self.can_turn_off(&package) {
            answer(Err("This app is turned off. You can turn it on again in APKLander's settings".into()));
            return;
        }
        if matches!(self.android, Android::Downloading) {
            answer(Err(DOWNLOADING.into()));
            return;
        }
        if self.is_running() {
            unfreeze();
        } else {
            if self.apps.is_empty() {
                // This takes a while, and nothing else would show that something is happening.
                let text = "The app opens when Android is ready.";
                let duration = Some(Duration::from_secs(8));
                std::thread::spawn(move || dbus::notify(dbus::NAME, "Starting Android", text, duration));
            }
            self.start_android();
        }
        self.unfrozen_at = Instant::now();
        let window = self.next_window;
        self.next_window += 1;
        // The bridge hears about it once the desktop has decided on a size and Android is running.
        self.backend.open(window, &package, &launcher::app_id(&package));
        let app = App {
            package,
            clicked,
            reply,
            token,
            shown: false,
            placement: Placement::Unknown,
            size: None,
            sent_size: None,
            resized_at: Instant::now(),
            pointer: (0.0, 0.0),
            mouse_down: false,
            right_click: None,
        };
        self.apps.insert(window, app);
        self.commands.announce("AppsChanged");
    }

    /// Waydroid freezes Android when Android's screen turns off. The bridge keeps it on while apps are open, but
    /// it could turn off just before the bridge hears about the first one. So this checks until the app is
    /// visible. The same goes for app files until Android has read them. Returns when to call this again.
    fn keep_unfrozen(&mut self) -> Option<Duration> {
        let is_reading = |request: &Request| {
            matches!(request, Request::File { described: None, .. } | Request::Extra { started: false, .. })
        };
        let is_waiting = self.apps.values().any(|app| !app.shown) || self.requests.values().any(is_reading);
        if !self.is_running() || !is_waiting {
            return None;
        }
        if self.unfrozen_at.elapsed() >= UNFREEZE_INTERVAL {
            unfreeze();
            self.unfrozen_at = Instant::now();
        }
        Some(UNFREEZE_INTERVAL)
    }

    /// Tells Android about new window sizes. Returns when to call this again.
    fn send_sizes(&mut self) -> Option<Duration> {
        let is_dark = self.is_dark().unwrap_or(false);
        let Android::Running(bridge) = &self.android else {
            return None;
        };
        let mut next: Option<Duration> = None;
        for (&window, app) in &mut self.apps {
            let Some(size) = app.size.filter(|size| app.sent_size != Some(*size)) else {
                continue;
            };
            if app.sent_size.is_none() {
                if matches!(app.placement, Placement::Unknown) {
                    app.placement = if self.backend.place(window, is_dark) {
                        // The window is visible now.
                        if let Some(token) = app.token.take() {
                            self.backend.activate(window, Some(&token));
                        }
                        Placement::Asked(Instant::now())
                    } else {
                        Placement::Done
                    };
                }
                if let Placement::Asked(at) = app.placement {
                    let wait = PLACE_TIMEOUT.saturating_sub(at.elapsed());
                    if !wait.is_zero() {
                        next = Some(next.map_or(wait, |next| next.min(wait)));
                        continue;
                    }
                }
                send(bridge, &ToBridge::Open { window, size, clicked: app.clicked, package: &app.package });
            } else {
                let wait = RESIZE_INTERVAL.saturating_sub(app.resized_at.elapsed());
                if !wait.is_zero() {
                    next = Some(next.map_or(wait, |next| next.min(wait)));
                    continue;
                }
                send(bridge, &ToBridge::Resize { window, size });
            }
            app.sent_size = Some(size);
            app.resized_at = Instant::now();
        }
        next
    }

    fn bridge_message(&mut self, message: FromBridge) {
        if let Some(last_work) = &mut self.woken_for_work {
            *last_work = Instant::now();
        }
        match message {
            FromBridge::Hello { version } if version != VERSION => {
                eprintln!("apklander: the bridge uses protocol version {version}, but this is {VERSION}");
                let problem = "APKLander was updated, but part of it is still running in the old version. \
                               Restart the computer to finish the update";
                self.end_all(problem);
                self.set_android(Android::Stopped(Some(problem.into())));
            }
            FromBridge::Hello { .. } => {}
            FromBridge::Opened { window, label } => {
                self.backend.set_title(window, &label);
                self.reply(window, Ok(()));
            }
            FromBridge::NewBuffer { window, id, buffer } => self.backend.add_buffer(window, id, buffer),
            FromBridge::Show { window, buffer } => {
                self.backend.show(window, buffer);
                if let Some(app) = self.apps.get_mut(&window) {
                    if let Some(token) = app.token.take() {
                        self.backend.activate(window, Some(&token));
                    }
                    let is_first = !std::mem::replace(&mut app.shown, true);
                    if is_first && self.focused == Some(window) {
                        // Android didn't know the window yet when it got the focus.
                        self.send(&ToBridge::Focus { window });
                    }
                }
            }
            FromBridge::Closed { window } => self.close(window),
            FromBridge::Failed { window, message } => {
                eprintln!("apklander: {message}");
                if let Some(app) = self.apps.get(&window).filter(|app| app.reply.is_none()) {
                    // Whoever opened it has already heard that it worked.
                    let package = app.package.clone();
                    std::thread::spawn(move || dbus::notify_error(&package, &message));
                } else {
                    self.reply(window, Err(message));
                }
                self.close(window);
                self.send(&ToBridge::Close { window });
            }
            // Windows work without menu entries, so failing here isn't fatal.
            FromBridge::App { system, package, abi, label, icon } => {
                if let Err(error) = self.launcher.add(&package, &label, system, abi, icon) {
                    eprintln!("apklander: can't add {package:?} to the app menu: {error}");
                }
            }
            FromBridge::AppsListed => {
                if let Err(error) = self.launcher.finish() {
                    eprintln!("apklander: can't clean up the app menu: {error}");
                }
                self.commands.announce("AppsChanged");
                self.commands.announce("ExtrasChanged");
            }
            FromBridge::Packages(list) => match files::read_small(list, MAX_PACKAGES) {
                Ok(list) => {
                    self.packages = packages::parse(&String::from_utf8_lossy(&list)).into();
                    self.apply_settings();
                }
                Err(error) => eprintln!("apklander: can't read the list of packages: {error}"),
            },
            FromBridge::Google(google) => self.google_known(google),
            FromBridge::Connected(connected) => {
                if self.connected != connected {
                    self.connected = connected;
                    self.commands.announce("StatusChanged");
                }
            }
            FromBridge::Copied(copied) => self.copied_in_android(copied),
            FromBridge::Notification(notification) => self.notify(notification),
            FromBridge::NotificationGone { id } => {
                self.notifications.remove(&id);
                self.notifier.remove(id);
            }
            FromBridge::Player(player, cover) => {
                if !launcher::is_package_name(&player.package) {
                    return eprintln!("apklander: {:?} plays something, but isn't an app", player.package);
                }
                if let Err(error) = self.players.show(player, cover) {
                    eprintln!("apklander: can't show what an app plays: {error}");
                }
            }
            FromBridge::PlayerGone { package } => self.players.remove(&package),
            FromBridge::Done { request, result } => match self.requests.remove(&request) {
                Some(Request::App(reply)) => drop(reply.try_send(result.map(drop))),
                Some(Request::GoogleId(reply)) => drop(reply.try_send(result)),
                Some(Request::Extra { extra: Extra::GooglePlay, reply, .. }) if result.is_ok() => {
                    self.replace_google(false, reply)
                }
                Some(Request::Extra { reply, .. }) => {
                    let _ = reply.try_send(result.map(drop));
                    self.commands.announce("ExtrasChanged");
                }
                Some(Request::File { described, reply }) => {
                    let result =
                        result.and_then(|_| described.ok_or_else(|| "Android didn't describe it".into()));
                    let _ = reply.try_send(result);
                }
                Some(Request::Setting(key)) => {
                    if let Err(error) = result {
                        eprintln!("apklander: Android didn't accept {key}: {error}");
                    }
                }
                Some(Request::Click) => {
                    if let Err(error) = result {
                        eprintln!("apklander: a click on a notification did nothing: {error}");
                    }
                }
                None => {}
            },
            FromBridge::File { request, file, icon } => {
                if let Some(Request::File { described, .. }) = self.requests.get_mut(&request) {
                    let name = launcher::clean_name(&file.name, &file.package);
                    let icon = launcher::read_icon(icon).unwrap_or_default();
                    *described = Some((AppFile { name, ..file }, icon));
                }
            }
            FromBridge::Progress { request, percent } => match self.requests.get_mut(&request) {
                Some(Request::File { described: Some((file, _)), .. }) => {
                    self.commands.install_progress(&file.package, percent)
                }
                Some(Request::Extra { extra, started, .. }) => {
                    *started = true;
                    self.commands.install_progress(extra.name(), percent);
                }
                _ => {}
            },
        }
    }

    fn reply(&mut self, window: WindowId, result: std::result::Result<(), String>) {
        if let Some(reply) = self.apps.get_mut(&window).and_then(|app| app.reply.take()) {
            // Whoever asked may have stopped waiting.
            let _ = reply.try_send(result);
        }
    }

    fn close(&mut self, window: WindowId) {
        self.apps.remove(&window);
        self.backend.close(window);
        self.commands.announce("AppsChanged");
    }

    fn window_event(&mut self, event: Event) {
        match event {
            Event::Resized { window, width, height, scale } => {
                if let Some(app) = self.apps.get_mut(&window) {
                    let dpi = (BASE_DPI * scale).round() as u32;
                    app.size = Some(DisplaySize { width: width.max(1), height: height.max(1), dpi });
                }
            }
            Event::Placed { window } => {
                if let Some(app) = self.apps.get_mut(&window) {
                    app.placement = Placement::Done;
                }
            }
            Event::CloseRequested { window } => {
                self.reply(window, Err("the window was closed".into()));
                self.close(window);
                self.send(&ToBridge::Close { window })
            }
            Event::BufferReleased { window, buffer } => self.send(&ToBridge::Release { window, buffer }),
            Event::Focused { window } => {
                self.focused = Some(window);
                self.send(&ToBridge::Focus { window })
            }
            Event::Key { window, key: Key::Code { code, meta }, action } => {
                self.send(&ToBridge::Key { window, action, keycode: code, meta })
            }
            Event::Key { window, key: Key::Character(character), .. } => {
                self.send(&ToBridge::Character { window, character })
            }
            Event::PointerMoved { window, x, y } => {
                let Some(app) = self.apps.get_mut(&window) else {
                    return;
                };
                app.pointer = (x, y);
                let message = match app.mouse_down {
                    true => ToBridge::Touch { window, phase: TouchPhase::Move, id: MOUSE_FINGER, x, y },
                    false => ToBridge::Hover { window, inside: true, x, y },
                };
                self.send(&message);
            }
            Event::PointerLeft { window } => {
                let Some(app) = self.apps.get_mut(&window) else {
                    return;
                };
                let (x, y) = app.pointer;
                if std::mem::take(&mut app.mouse_down) {
                    self.send(&ToBridge::Touch { window, phase: TouchPhase::Up, id: MOUSE_FINGER, x, y });
                }
                self.right_button(window, false);
                self.send(&ToBridge::Hover { window, inside: false, x, y })
            }
            Event::ClipboardChanged(clip) => self.copied_on_desktop(clip),
            Event::Button { window, button, pressed } => self.button(window, button, pressed),
            Event::Scrolled { window, horizontal, vertical } => {
                let Some(app) = self.apps.get(&window) else {
                    return;
                };
                let (x, y) = app.pointer;
                self.send(&ToBridge::Scroll { window, x, y, horizontal, vertical })
            }
            Event::Touch { window, id, phase, x, y } => {
                self.send(&ToBridge::Touch { window, phase, id: id as u32, x, y })
            }
        }
    }

    /// The left button is a finger, because that is what apps are made for. The side button goes back.
    fn button(&mut self, window: WindowId, button: u32, pressed: bool) {
        let Some(app) = self.apps.get_mut(&window) else {
            return;
        };
        match button {
            BUTTON_LEFT => {
                app.mouse_down = pressed;
                let phase = if pressed { TouchPhase::Down } else { TouchPhase::Up };
                let (x, y) = app.pointer;
                self.send(&ToBridge::Touch { window, phase, id: MOUSE_FINGER, x, y })
            }
            BUTTON_RIGHT => self.right_button(window, pressed),
            BUTTON_SIDE | BUTTON_BACK => {
                let action = if pressed { KeyAction::Press } else { KeyAction::Release };
                self.send(&ToBridge::Key { window, action, keycode: keys::BACK, meta: 0 })
            }
            _ => {}
        }
    }

    /// Most apps are made for fingers. They show their menus when something is held down, and not for a right click.
    fn right_button(&mut self, window: WindowId, pressed: bool) {
        let wanted = matches!(self.config.get(RIGHT_CLICK), Ok(Value::Text(kind)) if kind == "mouse");
        let Some(app) = self.apps.get_mut(&window) else {
            return;
        };
        let mouse = if pressed { Some(wanted) } else { app.right_click };
        app.right_click = mouse.filter(|_| pressed);
        if let Some(mouse) = mouse {
            let (x, y) = app.pointer;
            self.send(&ToBridge::RightClick { window, mouse, pressed, x, y })
        }
    }
}
