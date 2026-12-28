// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon's D-Bus interface, and the client side that the CLI uses.

use std::{
    collections::HashMap,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    sync::{Arc, mpsc},
};

use async_channel::Sender;
use rustix::event::{EventfdFlags, eventfd};
use zbus::{blocking, fdo, interface};

use crate::Result;

pub const NAME: &str = "io.github.drazere.APKLander";
const PATH: &str = "/io/github/drazere/APKLander";

pub enum Command {
    /// Open an app or bring it to the front, then report whether that worked. The token comes from the
    /// desktop and allows the window to take the focus.
    Open { package: String, token: Option<String>, reply: Sender<std::result::Result<(), String>> },
}

/// Commands from D-Bus, for the daemon's main loop.
pub struct Commands {
    receiver: mpsc::Receiver<Command>,
    wake: Arc<OwnedFd>,
    _connection: blocking::Connection,
}

impl Commands {
    pub fn take(&self) -> Vec<Command> {
        // Only resets the wake-up. It fails if there was none, which is fine.
        let _ = rustix::io::read(&self.wake, &mut [0; 8]);
        self.receiver.try_iter().collect()
    }
}

impl AsFd for Commands {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.wake.as_fd()
    }
}

struct Service {
    sender: mpsc::Sender<Command>,
    wake: Arc<OwnedFd>,
}

#[interface(name = "io.github.drazere.APKLander")]
impl Service {
    /// Opens an app, given its package name. The token is an XDG activation token, or empty.
    async fn open(&self, package: String, token: String) -> fdo::Result<()> {
        let (reply, result) = async_channel::bounded(1);
        let stopping = || fdo::Error::Failed("the daemon is stopping".into());
        let token = Some(token).filter(|token| !token.is_empty());
        self.sender.send(Command::Open { package, token, reply }).map_err(|_| stopping())?;
        rustix::io::write(&self.wake, &1u64.to_ne_bytes()).map_err(|_| stopping())?;
        result.recv().await.map_err(|_| stopping())?.map_err(fdo::Error::Failed)
    }
}

/// Makes the daemon reachable. Fails if one is already running.
pub fn serve() -> Result<Commands> {
    let (sender, receiver) = mpsc::channel();
    let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?);
    let connection = blocking::connection::Builder::session()?
        .serve_at(PATH, Service { sender, wake: wake.clone() })?
        .build()?;
    connection
        .request_name_with_flags(NAME, fdo::RequestNameFlags::DoNotQueue.into())
        .map_err(|_| "the daemon is already running")?;
    Ok(Commands { receiver, wake, _connection: connection })
}

/// Asks the running daemon to open an app.
pub fn open(package: &str) -> Result<()> {
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    let result =
        blocking::Connection::session()?.call_method(Some(NAME), PATH, Some(NAME), "Open", &(package, token));
    match result {
        Ok(_) => Ok(()),
        Err(zbus::Error::MethodError(name, message, _)) => Err(match name.as_str() {
            "org.freedesktop.DBus.Error.ServiceUnknown" => {
                "the daemon isn't running. Start it with: apklander daemon".into()
            }
            _ => message.unwrap_or_else(|| name.to_string()),
        }
        .into()),
        Err(error) => Err(error.into()),
    }
}

/// Shows an error on the desktop, for apps started from a menu.
pub fn notify(package: &str, error: &dyn std::fmt::Display) {
    let name = "org.freedesktop.Notifications";
    // Some desktops show the text as HTML.
    let text = error.to_string().replace('&', "&amp;").replace('<', "&lt;");
    let title = format!("Can't open {package}");
    let (actions, hints) = ([""; 0], HashMap::<&str, zbus::zvariant::Value>::new());
    let message = ("APKLander", 0u32, "dialog-error", title, text, actions.as_slice(), hints, -1i32);
    // The error is printed as well, so nothing is lost without a notification service.
    let _ = blocking::Connection::session().and_then(|session| {
        session.call_method(Some(name), "/org/freedesktop/Notifications", Some(name), "Notify", &message)
    });
}
