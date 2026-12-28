// SPDX-License-Identifier: GPL-3.0-or-later
//! The background service: connects apps inside Android with windows on the desktop.

use std::{
    collections::{BTreeSet, HashMap},
    os::fd::{AsFd, OwnedFd},
    time::{Duration, Instant},
};

use rustix::fs::inotify;

use crate::{
    Result,
    bridge::Bridge,
    config::{self, Config, SETTINGS, Value},
    dbus::{self, AppInfo, Command, Commands, Reply},
    desktop, keys,
    launcher::{self, Launcher},
    protocol::{AppAction, DisplaySize, FromBridge, RequestId, ToBridge, VERSION},
    waydroid,
    wayland::Wayland,
    window::{Backend, Event, KeyAction, TouchPhase, WindowId},
};

const BUTTON_LEFT: u32 = 0x110;
const BUTTON_SIDE: u32 = 0x113;
const BUTTON_BACK: u32 = 0x116;

/// The mouse acts as this finger. Real fingers are counted from 0.
const MOUSE_FINGER: u32 = 1000;

/// Resizing makes an app lay itself out again, so it isn't done more often than this.
const RESIZE_INTERVAL: Duration = Duration::from_millis(80);

/// How often to make sure that Android isn't frozen while an app is opening.
const UNFREEZE_INTERVAL: Duration = Duration::from_millis(250);

/// How long to wait for more work before Android is frozen again, if it was only woken up to change something.
const REFREEZE_DELAY: Duration = Duration::from_secs(2);

/// Android's density at a scale of 1.
const BASE_DPI: f64 = 160.0;

struct Daemon {
    backend: Box<dyn Backend>,
    bridge: Bridge,
    commands: Commands,
    launcher: Launcher,
    config: Config,
    config_changes: OwnedFd,
    /// Unknown until the desktop has answered.
    desktop_is_dark: Option<bool>,
    /// What Android's settings were last set to.
    android: HashMap<&'static str, String>,
    requests: HashMap<RequestId, Request>,
    next_request: RequestId,
    /// Set while Android is only awake for us. The time of the last sign of work.
    woken_for_work: Option<Instant>,
    apps: HashMap<WindowId, App>,
    next_window: WindowId,
    unfrozen_at: Instant,
    caps_lock: bool,
    num_lock: bool,
}

/// Something Android was asked to do and hasn't answered yet.
enum Request {
    Setting(&'static str),
    App(Reply<()>),
}

struct App {
    package: String,
    /// Answers the `Open` command. Used once.
    reply: Option<Reply<()>>,
    /// From the desktop, to give the window the focus once it's visible.
    token: Option<String>,
    /// The app has drawn something, so the window is visible.
    shown: bool,
    /// What the window needs, and what Android was last told.
    size: Option<DisplaySize>,
    sent_size: Option<DisplaySize>,
    resized_at: Instant,
    pointer: (f32, f32),
    mouse_down: bool,
    held_keys: BTreeSet<u32>,
}

/// Runs until something fails, such as the desktop or Android going away.
pub fn run() -> Result<()> {
    let commands = dbus::serve()?;
    let backend = Box::new(Wayland::connect()?);
    let (config, config_changes) = load_config()?;
    let was_frozen = waydroid::is_frozen()?;
    waydroid::unfreeze()?;
    let bridge = Bridge::connect(&waydroid::bridge_socket()?)?;
    let launcher = Launcher::new()?;
    let queue = commands.queue();
    desktop::watch_dark(move |dark| {
        queue.push(Command::DesktopIsDark(dark));
    });
    println!("apklander: ready");
    let mut daemon = Daemon {
        backend,
        bridge,
        commands,
        launcher,
        config,
        config_changes,
        desktop_is_dark: None,
        android: HashMap::new(),
        requests: HashMap::new(),
        next_request: 1,
        woken_for_work: was_frozen.then(Instant::now),
        apps: HashMap::new(),
        next_window: 1,
        unfrozen_at: Instant::now(),
        caps_lock: false,
        num_lock: false,
    };
    daemon.apply_settings()?;
    daemon.run()
}

/// The settings, and something that becomes readable when the file changes.
fn load_config() -> Result<(Config, OwnedFd)> {
    let path = config::path()?;
    let folder = path.parent().ok_or("the settings file has no folder")?;
    std::fs::create_dir_all(folder)?;
    let changes = inotify::init(inotify::CreateFlags::CLOEXEC | inotify::CreateFlags::NONBLOCK)?;
    // Most programs replace files instead of writing to them, so the folder is watched.
    let events = inotify::WatchFlags::CLOSE_WRITE | inotify::WatchFlags::MOVED_TO | inotify::WatchFlags::DELETE;
    inotify::add_watch(&changes, folder, events)?;
    let config = Config::load(path)?;
    report_problems(&config);
    Ok((config, changes))
}

fn report_problems(config: &Config) {
    for problem in config.problems() {
        eprintln!("apklander: settings: {problem}");
    }
}

impl Daemon {
    fn run(mut self) -> Result<()> {
        loop {
            let timeout = [self.send_sizes()?, self.keep_unfrozen()?, self.refreeze()?].into_iter().flatten().min();
            let others = [self.bridge.as_fd(), self.commands.as_fd(), self.config_changes.as_fd()];
            let ready = self.backend.wait(&others, timeout)?;
            for event in self.backend.take_events() {
                self.window_event(event)?;
            }
            if ready[0] {
                while let Some(message) = self.bridge.receive()? {
                    self.bridge_message(message)?;
                }
            }
            if ready[1] {
                for command in self.commands.take() {
                    self.command(command)?;
                }
            }
            if ready[2] {
                // What changed doesn't matter, because only one file is of interest.
                while rustix::io::read(&self.config_changes, &mut [0; 4096]).is_ok() {}
                self.reload_config()?;
            }
        }
    }

    fn command(&mut self, command: Command) -> Result<()> {
        // Whoever asked may have stopped waiting, so failing to answer is fine.
        match command {
            Command::Open { package, token, reply } => {
                self.open(package, token, reply);
                // The time zone may have changed since the last time.
                return self.apply_settings();
            }
            Command::Settings { reply } => {
                let get = |key| self.config.get(key).ok().map(|value| (key, value));
                let _ = reply.try_send(Ok(SETTINGS.iter().filter_map(|setting| get(setting.key)).collect()));
            }
            Command::Set { key, value, reply } => {
                let result = self.set(&key, &value).map_err(|error| error.to_string());
                let _ = reply.try_send(result);
                return self.apply_settings();
            }
            Command::Apps { reply } => {
                let info = |app: launcher::App| AppInfo {
                    is_open: self.apps.values().any(|open| open.package == app.package),
                    internet: self.config.is_on(&format!("apps.{}.internet", app.package)),
                    app,
                };
                let _ = reply.try_send(Ok(self.launcher.apps().map(info).collect()));
            }
            Command::ShowInMenu { package, shown, reply } => {
                let _ = reply.try_send(self.launcher.show(&package, shown).map_err(|error| error.to_string()));
                self.commands.announce("AppsChanged");
            }
            Command::App { package, action, reply } => return self.act_on_app(&package, action, reply),
            Command::DesktopIsDark(dark) => {
                self.desktop_is_dark = Some(dark);
                return self.apply_settings();
            }
        }
        Ok(())
    }

    fn set(&mut self, key: &str, value: &Value) -> Result<()> {
        // The file may have been edited just now.
        self.config = Config::load(config::path()?)?;
        self.config.set(key, value)?;
        self.commands.announce(if key.starts_with("apps.") { "AppsChanged" } else { "SettingsChanged" });
        Ok(())
    }

    fn reload_config(&mut self) -> Result<()> {
        match Config::load(config::path()?) {
            Ok(config) if config == self.config => return Ok(()),
            Ok(config) => self.config = config,
            // Someone may be in the middle of editing it. The last good settings stay.
            Err(error) => {
                eprintln!("apklander: settings: {error}");
                return Ok(());
            }
        }
        report_problems(&self.config);
        self.commands.announce("SettingsChanged");
        self.commands.announce("AppsChanged");
        self.apply_settings()
    }

    /// What Android's settings should be.
    fn wanted_settings(&self) -> Vec<(&'static str, String)> {
        let text = |key| self.config.get(key).map(|value| value.to_string()).unwrap_or_default();
        let dark = match text("appearance.dark_mode").as_str() {
            "desktop" => self.desktop_is_dark,
            other => Some(other == "on"),
        };
        let time_zone = match text("appearance.timezone") {
            zone if zone == "host" => desktop::time_zone(),
            zone => zone,
        };
        let blocked: Vec<_> = if self.config.is_on("network.internet") {
            let blocked = |app: &&str| !self.config.is_on(&format!("apps.{app}.internet"));
            self.config.apps().filter(blocked).collect()
        } else {
            vec!["*"]
        };
        // Nothing is sent until the desktop has answered.
        let dark = dark.map(|dark| ("dark_mode", dark.to_string()));
        let others = [
            ("text_size", text("appearance.text_size")),
            ("timezone", time_zone),
            ("icon_badge", text("appearance.icon_badge")),
            ("microphone", text("devices.microphone")),
            ("camera", text("devices.camera")),
            ("location", text("devices.location")),
            ("offline_apps", blocked.join(" ")),
        ];
        dark.into_iter().chain(others).collect()
    }

    /// Tells Android about settings that changed.
    fn apply_settings(&mut self) -> Result<()> {
        for (key, value) in self.wanted_settings() {
            if self.android.get(key) == Some(&value) {
                continue;
            }
            let request = self.request(Request::Setting(key))?;
            self.bridge.send(&ToBridge::Set { request, key, value: &value })?;
            self.android.insert(key, value);
        }
        Ok(())
    }

    fn act_on_app(&mut self, package: &str, action: AppAction, reply: Reply<()>) -> Result<()> {
        if !self.launcher.has(package) {
            let _ = reply.try_send(Err(format!("{package} isn't installed")));
            return Ok(());
        }
        let request = self.request(Request::App(reply))?;
        self.bridge.send(&ToBridge::App { request, action, package })
    }

    /// Prepares for asking Android to do something, which needs it to be awake.
    fn request(&mut self, request: Request) -> Result<RequestId> {
        if self.woken_for_work.is_some() || (self.apps.is_empty() && waydroid::is_frozen()?) {
            waydroid::unfreeze()?;
            self.woken_for_work = Some(Instant::now());
        }
        let id = self.next_request;
        self.next_request = self.next_request.wrapping_add(1);
        self.requests.insert(id, request);
        Ok(id)
    }

    /// Freezes Android again if it was only woken up for a request. Returns when to call this again.
    fn refreeze(&mut self) -> Result<Option<Duration>> {
        let Some(last_work) = self.woken_for_work else {
            return Ok(None);
        };
        if !self.apps.is_empty() {
            // From here on the bridge decides, by keeping Android's screen on.
            self.woken_for_work = None;
            return Ok(None);
        }
        let wait = REFREEZE_DELAY.saturating_sub(last_work.elapsed());
        if !self.requests.is_empty() || !wait.is_zero() {
            return Ok(Some(wait.max(UNFREEZE_INTERVAL)));
        }
        self.woken_for_work = None;
        waydroid::freeze()?;
        Ok(None)
    }

    fn open(&mut self, package: String, token: Option<String>, reply: Reply<()>) {
        if let Some((&window, app)) = self.apps.iter_mut().find(|(_, app)| app.package == package) {
            if app.shown {
                self.backend.activate(window, token.as_deref());
            } else {
                app.token = token;
            }
            let _ = reply.try_send(Ok(()));
            return;
        }
        if let Err(error) = waydroid::unfreeze() {
            let _ = reply.try_send(Err(error.to_string()));
            return;
        }
        self.unfrozen_at = Instant::now();
        let window = self.next_window;
        self.next_window += 1;
        // The bridge hears about it once the desktop has decided on a size.
        self.backend.open(window, &package, &launcher::app_id(&package));
        let app = App {
            package,
            reply: Some(reply),
            token,
            shown: false,
            size: None,
            sent_size: None,
            resized_at: Instant::now(),
            pointer: (0.0, 0.0),
            mouse_down: false,
            held_keys: BTreeSet::new(),
        };
        self.apps.insert(window, app);
        self.commands.announce("AppsChanged");
    }

    /// Waydroid freezes Android when Android's screen turns off. The bridge keeps it on while apps are open, but
    /// it could turn off just before the bridge hears about the first one. So this checks until the app is
    /// visible. Returns when to call this again.
    fn keep_unfrozen(&mut self) -> Result<Option<Duration>> {
        if self.apps.values().all(|app| app.shown) {
            return Ok(None);
        }
        if self.unfrozen_at.elapsed() >= UNFREEZE_INTERVAL {
            waydroid::unfreeze()?;
            self.unfrozen_at = Instant::now();
        }
        Ok(Some(UNFREEZE_INTERVAL))
    }

    /// Tells Android about new window sizes. Returns when to call this again.
    fn send_sizes(&mut self) -> Result<Option<Duration>> {
        let mut next: Option<Duration> = None;
        for (&window, app) in &mut self.apps {
            let Some(size) = app.size.filter(|size| app.sent_size != Some(*size)) else {
                continue;
            };
            if app.sent_size.is_none() {
                self.bridge.send(&ToBridge::Open { window, size, package: &app.package })?;
            } else {
                let wait = RESIZE_INTERVAL.saturating_sub(app.resized_at.elapsed());
                if !wait.is_zero() {
                    next = Some(next.map_or(wait, |next| next.min(wait)));
                    continue;
                }
                self.bridge.send(&ToBridge::Resize { window, size })?;
            }
            app.sent_size = Some(size);
            app.resized_at = Instant::now();
        }
        Ok(next)
    }

    fn bridge_message(&mut self, message: FromBridge) -> Result<()> {
        if let Some(last_work) = &mut self.woken_for_work {
            *last_work = Instant::now();
        }
        match message {
            FromBridge::Hello { version } if version != VERSION => {
                return Err(format!(
                    "the bridge in Android uses protocol version {version}, but this is {VERSION}. \
                     Update both to the same release."
                )
                .into());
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
                    app.shown = true;
                    if let Some(token) = app.token.take() {
                        self.backend.activate(window, Some(&token));
                    }
                }
            }
            FromBridge::Closed { window } => self.close(window),
            FromBridge::Failed { window, message } => {
                eprintln!("apklander: {message}");
                self.reply(window, Err(message));
                self.close(window);
            }
            // Windows work without menu entries, so failing here isn't fatal.
            FromBridge::App { system, package, label, icon } => {
                if let Err(error) = self.launcher.add(&package, &label, system, icon) {
                    eprintln!("apklander: can't add {package:?} to the app menu: {error}");
                }
            }
            FromBridge::AppsListed => {
                if let Err(error) = self.launcher.finish() {
                    eprintln!("apklander: can't clean up the app menu: {error}");
                }
                self.commands.announce("AppsChanged");
            }
            FromBridge::Done { request, result } => match self.requests.remove(&request) {
                Some(Request::App(reply)) => drop(reply.try_send(result)),
                Some(Request::Setting(key)) => {
                    if let Err(error) = result {
                        eprintln!("apklander: Android didn't accept {key}: {error}");
                    }
                }
                None => {}
            },
        }
        Ok(())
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

    fn window_event(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Resized { window, width, height, scale } => {
                if let Some(app) = self.apps.get_mut(&window) {
                    let dpi = (BASE_DPI * scale).round() as u32;
                    app.size = Some(DisplaySize { width: width.max(1), height: height.max(1), dpi });
                }
                Ok(())
            }
            Event::CloseRequested { window } => {
                self.reply(window, Err("the window was closed".into()));
                self.close(window);
                self.bridge.send(&ToBridge::Close { window })
            }
            Event::BufferReleased { window, buffer } => {
                self.bridge.send(&ToBridge::Release { window, buffer })
            }
            Event::Locks { caps, num } => {
                (self.caps_lock, self.num_lock) = (caps, num);
                Ok(())
            }
            Event::KeyboardFocus { window, focused: true } => self.bridge.send(&ToBridge::Focus { window }),
            Event::KeyboardFocus { window, focused: false } => {
                // The desktop doesn't say when these are released, so they would stay down forever.
                let held = self.apps.get(&window).map(|app| app.held_keys.clone()).unwrap_or_default();
                held.into_iter().try_for_each(|code| self.key(window, code, KeyAction::Release))
            }
            Event::Key { window, code, action } => self.key(window, code, action),
            Event::PointerMoved { window, x, y } => {
                let Some(app) = self.apps.get_mut(&window) else {
                    return Ok(());
                };
                app.pointer = (x, y);
                self.bridge.send(&match app.mouse_down {
                    true => ToBridge::Touch { window, phase: TouchPhase::Move, id: MOUSE_FINGER, x, y },
                    false => ToBridge::Hover { window, inside: true, x, y },
                })
            }
            Event::PointerLeft { window } => {
                let Some(app) = self.apps.get_mut(&window) else {
                    return Ok(());
                };
                let (x, y) = app.pointer;
                if std::mem::take(&mut app.mouse_down) {
                    self.bridge.send(&ToBridge::Touch {
                        window,
                        phase: TouchPhase::Up,
                        id: MOUSE_FINGER,
                        x,
                        y,
                    })?;
                }
                self.bridge.send(&ToBridge::Hover { window, inside: false, x, y })
            }
            Event::Button { window, button, pressed } => self.button(window, button, pressed),
            Event::Scrolled { window, horizontal, vertical } => {
                let Some(app) = self.apps.get(&window) else {
                    return Ok(());
                };
                let (x, y) = app.pointer;
                self.bridge.send(&ToBridge::Scroll { window, x, y, horizontal, vertical })
            }
            Event::Touch { window, id, phase, x, y } => {
                self.bridge.send(&ToBridge::Touch { window, phase, id: id as u32, x, y })
            }
        }
    }

    /// The left button is a finger, because that is what apps are made for. The side button goes back.
    fn button(&mut self, window: WindowId, button: u32, pressed: bool) -> Result<()> {
        let Some(app) = self.apps.get_mut(&window) else {
            return Ok(());
        };
        match button {
            BUTTON_LEFT => {
                app.mouse_down = pressed;
                let phase = if pressed { TouchPhase::Down } else { TouchPhase::Up };
                let (x, y) = app.pointer;
                self.bridge.send(&ToBridge::Touch { window, phase, id: MOUSE_FINGER, x, y })
            }
            BUTTON_SIDE | BUTTON_BACK => {
                let action = if pressed { KeyAction::Press } else { KeyAction::Release };
                self.bridge.send(&ToBridge::Key { window, action, keycode: keys::BACK, meta: 0 })
            }
            _ => Ok(()),
        }
    }

    fn key(&mut self, window: WindowId, code: u32, action: KeyAction) -> Result<()> {
        let Some(app) = self.apps.get_mut(&window) else {
            return Ok(());
        };
        if action == KeyAction::Release {
            app.held_keys.remove(&code);
        } else {
            app.held_keys.insert(code);
        }
        let Some(keycode) = keys::to_android(code) else {
            return Ok(());
        };
        let meta = keys::meta(app.held_keys.iter().copied(), self.caps_lock, self.num_lock);
        self.bridge.send(&ToBridge::Key { window, action, keycode, meta })
    }
}
