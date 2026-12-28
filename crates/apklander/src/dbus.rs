// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon's D-Bus interface, and the client side that the CLI uses.

use std::{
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
    /// Open an app, then report whether that worked.
    Open { package: String, reply: Sender<std::result::Result<(), String>> },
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
    /// Opens an app, given its package name.
    async fn open(&self, package: String) -> fdo::Result<()> {
        let (reply, result) = async_channel::bounded(1);
        let stopping = || fdo::Error::Failed("the daemon is stopping".into());
        self.sender.send(Command::Open { package, reply }).map_err(|_| stopping())?;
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
    let result =
        blocking::Connection::session()?.call_method(Some(NAME), PATH, Some(NAME), "Open", &(package,));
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
