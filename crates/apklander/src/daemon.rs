// SPDX-License-Identifier: GPL-3.0-or-later
//! The background service: connects apps inside Android with windows on the desktop.

use std::{
    collections::{BTreeSet, HashMap},
    os::fd::AsFd,
    time::{Duration, Instant},
};

use async_channel::Sender;

use crate::{
    Result,
    bridge::Bridge,
    dbus::{self, Command, Commands},
    keys,
    launcher::{self, Launcher},
    protocol::{DisplaySize, FromBridge, ToBridge, VERSION},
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

/// Android's density at a scale of 1.
const BASE_DPI: f64 = 160.0;

struct Daemon {
    backend: Box<dyn Backend>,
    bridge: Bridge,
    commands: Commands,
    launcher: Launcher,
    apps: HashMap<WindowId, App>,
    next_window: WindowId,
    unfrozen_at: Instant,
    caps_lock: bool,
    num_lock: bool,
}

struct App {
    package: String,
    /// Answers the `Open` command. Used once.
    reply: Option<Sender<std::result::Result<(), String>>>,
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
    waydroid::unfreeze()?;
    let bridge = Bridge::connect(&waydroid::bridge_socket()?)?;
    let launcher = Launcher::new()?;
    println!("apklander: ready");
    Daemon {
        backend,
        bridge,
        commands,
        launcher,
        apps: HashMap::new(),
        next_window: 1,
        unfrozen_at: Instant::now(),
        caps_lock: false,
        num_lock: false,
    }
    .run()
}

impl Daemon {
    fn run(mut self) -> Result<()> {
        loop {
            let timeout = [self.send_sizes()?, self.keep_unfrozen()?].into_iter().flatten().min();
            let ready = self.backend.wait(&[self.bridge.as_fd(), self.commands.as_fd()], timeout)?;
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
                    self.command(command);
                }
            }
        }
    }

    fn command(&mut self, command: Command) {
        let Command::Open { package, token, reply } = command;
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
            }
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
