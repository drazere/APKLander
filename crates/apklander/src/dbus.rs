// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon's D-Bus interface, and the client side that the CLI uses.

use std::{
    collections::HashMap,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    sync::{Arc, mpsc},
};

use async_channel::Sender;
use rustix::event::{EventfdFlags, eventfd};
use zbus::{
    blocking, fdo, interface,
    object_server::SignalEmitter,
    proxy::MethodFlags,
    zvariant::{self, OwnedValue},
};

use crate::{Result, android, config::Value, launcher::App, protocol::AppAction};

pub const NAME: &str = "io.github.drazere.APKLander";
const PATH: &str = "/io/github/drazere/APKLander";

pub type Reply<T> = Sender<std::result::Result<T, String>>;

pub enum Command {
    /// Open an app or bring it to the front, then report whether that worked. The token comes from the
    /// desktop and allows the window to take the focus.
    Open {
        package: String,
        token: Option<String>,
        reply: Reply<()>,
    },
    Settings {
        reply: Reply<Vec<(&'static str, Value)>>,
    },
    Set {
        key: String,
        value: Value,
        reply: Reply<()>,
    },
    Apps {
        reply: Reply<Vec<AppInfo>>,
    },
    ShowInMenu {
        package: String,
        shown: bool,
        reply: Reply<()>,
    },
    App {
        package: String,
        action: AppAction,
        reply: Reply<()>,
    },
    StartAndroid,
    Status {
        reply: Reply<Status>,
    },
    /// The settings that only this computer's administrator can change.
    Fixed {
        reply: Reply<Vec<String>>,
    },
    DesktopIsDark(bool),
    Android(android::Outcome),
}

/// Whether Android is "stopped", "starting" or "running", and what went wrong if it should be running.
pub type Status = (&'static str, String);

pub struct AppInfo {
    pub app: App,
    pub is_open: bool,
    pub internet: bool,
}

/// Commands from D-Bus, for the daemon's main loop.
pub struct Commands {
    receiver: mpsc::Receiver<Command>,
    queue: Queue,
    connection: blocking::Connection,
}

/// Hands commands to the main loop from any thread.
#[derive(Clone)]
pub struct Queue {
    sender: mpsc::Sender<Command>,
    wake: Arc<OwnedFd>,
}

impl Queue {
    pub fn push(&self, command: Command) -> Option<()> {
        self.sender.send(command).ok()?;
        rustix::io::write(&self.wake, &1u64.to_ne_bytes()).ok()?;
        Some(())
    }
}

impl Commands {
    pub fn take(&self) -> Vec<Command> {
        // Only resets the wake-up. It fails if there was none, which is fine.
        let _ = rustix::io::read(&self.queue.wake, &mut [0; 8]);
        self.receiver.try_iter().collect()
    }

    pub fn queue(&self) -> Queue {
        self.queue.clone()
    }

    /// Tells the panel that `Status`, `Settings` or `Apps` would now give another answer.
    pub fn announce(&self, signal: &str) {
        if let Err(error) = self.connection.emit_signal(None::<&str>, PATH, NAME, signal, &()) {
            eprintln!("apklander: can't send {signal}: {error}");
        }
    }
}

impl AsFd for Commands {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.queue.wake.as_fd()
    }
}

struct Service(Queue);

impl Service {
    async fn ask<T>(&self, command: impl FnOnce(Reply<T>) -> Command) -> fdo::Result<T> {
        let stopping = || fdo::Error::Failed("the daemon is stopping".into());
        let (reply, result) = async_channel::bounded(1);
        self.0.push(command(reply)).ok_or_else(stopping)?;
        result.recv().await.map_err(|_| stopping())?.map_err(fdo::Error::Failed)
    }
}

type Dictionary = HashMap<&'static str, zvariant::Value<'static>>;

#[interface(name = "io.github.drazere.APKLander")]
impl Service {
    /// Opens an app, given its package name. The token is an XDG activation token, or empty.
    async fn open(&self, package: String, token: String) -> fdo::Result<()> {
        let token = Some(token).filter(|token| !token.is_empty());
        self.ask(|reply| Command::Open { package, token, reply }).await
    }

    /// All settings that aren't about a single app.
    async fn settings(&self) -> fdo::Result<Dictionary> {
        let settings = self.ask(|reply| Command::Settings { reply }).await?;
        Ok(settings.into_iter().map(|(key, value)| (key, to_dbus(value))).collect())
    }

    /// Changes a setting. Those of an app are called like "apps.org.example.chat.internet".
    async fn set(&self, key: String, value: OwnedValue) -> fdo::Result<()> {
        let value = from_dbus(&value).ok_or_else(|| fdo::Error::InvalidArgs("unsupported type".into()))?;
        self.ask(|reply| Command::Set { key, value, reply }).await
    }

    /// The names of settings that are fixed for everyone on this computer.
    async fn fixed(&self) -> fdo::Result<Vec<String>> {
        self.ask(|reply| Command::Fixed { reply }).await
    }

    /// "android" is "stopped", "starting" or "running". "problem" is a text for people, or empty.
    async fn status(&self) -> fdo::Result<Dictionary> {
        let (android, problem) = self.ask(|reply| Command::Status { reply }).await?;
        Ok(HashMap::from([("android", android.into()), ("problem", problem.into())]))
    }

    /// Starts Android if it isn't running, without opening an app. `StatusChanged` tells how that goes.
    async fn start_android(&self) {
        self.0.push(Command::StartAndroid);
    }

    /// The installed apps that have an icon.
    async fn apps(&self) -> fdo::Result<Vec<Dictionary>> {
        let apps = self.ask(|reply| Command::Apps { reply }).await?;
        Ok(apps
            .into_iter()
            .map(|AppInfo { app, is_open, internet }| {
                HashMap::from([
                    ("package", app.package.into()),
                    ("name", app.name.into()),
                    ("icon", app.icon.to_string_lossy().into_owned().into()),
                    ("system", app.system.into()),
                    ("shown", app.shown.into()),
                    ("open", is_open.into()),
                    ("internet", internet.into()),
                ])
            })
            .collect())
    }

    /// Shows an app in the desktop's app menu, or hides it.
    async fn show_in_menu(&self, package: String, shown: bool) -> fdo::Result<()> {
        self.ask(|reply| Command::ShowInMenu { package, shown, reply }).await
    }

    /// Ends an app, including anything it does in the background.
    async fn stop(&self, package: String) -> fdo::Result<()> {
        self.ask(|reply| Command::App { package, action: AppAction::Stop, reply }).await
    }

    /// Deletes everything an app has saved, as if it was just installed.
    async fn clear_data(&self, package: String) -> fdo::Result<()> {
        self.ask(|reply| Command::App { package, action: AppAction::ClearData, reply }).await
    }

    async fn uninstall(&self, package: String) -> fdo::Result<()> {
        self.ask(|reply| Command::App { package, action: AppAction::Uninstall, reply }).await
    }

    #[zbus(signal)]
    async fn status_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn settings_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn apps_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;
}

fn to_dbus(value: Value) -> zvariant::Value<'static> {
    match value {
        Value::Switch(on) => on.into(),
        Value::Number(number) => number.into(),
        Value::Text(text) => text.into_owned().into(),
    }
}

fn from_dbus(value: &zvariant::Value) -> Option<Value> {
    Some(match value {
        zvariant::Value::Value(inner) => return from_dbus(inner),
        zvariant::Value::Bool(on) => Value::Switch(*on),
        zvariant::Value::F64(number) => Value::Number(*number),
        zvariant::Value::I32(number) => Value::Number((*number).into()),
        zvariant::Value::Str(text) => Value::Text(text.to_string().into()),
        _ => return None,
    })
}

/// Makes the daemon reachable. Fails if one is already running.
pub fn serve() -> Result<Commands> {
    let (sender, receiver) = mpsc::channel();
    let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?);
    let queue = Queue { sender, wake };
    let connection =
        blocking::connection::Builder::session()?.serve_at(PATH, Service(queue.clone()))?.build()?;
    connection
        .request_name_with_flags(NAME, fdo::RequestNameFlags::DoNotQueue.into())
        .map_err(|_| "the daemon is already running")?;
    Ok(Commands { receiver, queue, connection })
}

const NOT_RUNNING: &str = "org.freedesktop.DBus.Error.ServiceUnknown";
/// Instead of that, if the desktop could start the daemon but wasn't to do so.
const NOT_STARTED: &str = "org.freedesktop.DBus.Error.NameHasNoOwner";

/// Asks the daemon to open an app. The desktop starts the daemon for this if it's installed.
pub fn open(package: &str) -> Result<()> {
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    let result =
        blocking::Connection::session()?.call_method(Some(NAME), PATH, Some(NAME), "Open", &(package, token));
    match result {
        Ok(_) => Ok(()),
        Err(zbus::Error::MethodError(name, message, _)) => Err(match name.as_str() {
            NOT_RUNNING => "the daemon isn't running. Start it with: apklander daemon".into(),
            _ => message.unwrap_or_else(|| name.to_string()),
        }
        .into()),
        Err(error) => Err(error.into()),
    }
}

/// What the daemon says about Android, and about a problem with it. Doesn't start the daemon.
pub fn status() -> Result<(String, String)> {
    let daemon = blocking::Proxy::new(&blocking::Connection::session()?, NAME, PATH, NAME)?;
    let only_ask = MethodFlags::NoAutoStart.into();
    let status = match daemon.call_with_flags::<_, _, HashMap<String, OwnedValue>>("Status", only_ask, &()) {
        Err(zbus::Error::MethodError(name, ..)) if [NOT_RUNNING, NOT_STARTED].contains(&name.as_str()) => {
            return Ok(("stopped".into(), "the daemon isn't running".into()));
        }
        status => status?.ok_or("the daemon didn't answer")?,
    };
    let text =
        |key| status.get(key).and_then(|value| value.downcast_ref::<String>().ok()).unwrap_or_default();
    Ok((text("android"), text("problem")))
}

/// Shows an error on the desktop, for apps started from a menu.
pub fn notify_error(package: &str, error: &dyn std::fmt::Display) {
    notify("dialog-error", &format!("Can't open {package}"), &error.to_string());
}

pub fn notify(icon: &str, title: &str, text: &str) {
    let name = "org.freedesktop.Notifications";
    // Some desktops show the text as HTML.
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    let (actions, hints) = ([""; 0], HashMap::<&str, zvariant::Value>::new());
    let message = ("APKLander", 0u32, icon, title, text, actions.as_slice(), hints, -1i32);
    // The error is printed as well, so nothing is lost without a notification service.
    let _ = blocking::Connection::session().and_then(|session| {
        session.call_method(Some(name), "/org/freedesktop/Notifications", Some(name), "Notify", &message)
    });
}
