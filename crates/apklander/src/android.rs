// SPDX-License-Identifier: GPL-3.0-or-later
//! Starting Android and finding the bridge in it.

use std::{
    thread,
    time::{Duration, Instant},
};

use crate::{
    Result,
    bridge::Bridge,
    dbus::{Command, Queue},
    waydroid::{self, State},
};

const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// The first start after an update can take minutes on a slow computer.
const START_LIMIT: Duration = Duration::from_secs(300);

/// Restarting Waydroid's service takes a moment.
const RESTART_LIMIT: Duration = Duration::from_secs(20);

const DOWNLOAD_INTERVAL: Duration = Duration::from_secs(2);

const NOT_DOWNLOADED: &str =
    "Android isn't downloaded yet. If that isn't happening right now, run: sudo waydroid init";

pub struct Found {
    pub bridge: Bridge,
    /// Android had to be woken up for this.
    pub was_frozen: bool,
}

/// What `Command::Android` reports. `None` if Android isn't running and wasn't to be started.
pub type Outcome = std::result::Result<Option<Found>, String>;

/// Looks for the bridge in another thread, because Android takes a while to start.
pub fn find(start: bool, queue: Queue) {
    thread::spawn(move || {
        let outcome = wait_for_bridge(start).map_err(|error| error.to_string());
        // The first download can still be going on at login. Android then starts once it's done.
        let is_downloading = start && matches!(&outcome, Err(problem) if problem == NOT_DOWNLOADED);
        queue.push(Command::Android(outcome));
        if is_downloading {
            wait_for_download();
            queue.push(Command::StartAndroid);
        }
    });
}

fn wait_for_download() {
    while !waydroid::bridge_is_installed()
        || matches!(waydroid::state(true), Ok(State::NotDownloaded | State::Unreachable(_)) | Err(_))
    {
        thread::sleep(DOWNLOAD_INTERVAL);
    }
}

fn wait_for_bridge(start: bool) -> Result<Option<Found>> {
    let socket = waydroid::bridge_socket()?;
    let mut session = None;
    let mut was_frozen = false;
    let begin = Instant::now();
    while begin.elapsed() < START_LIMIT {
        match waydroid::state(start)? {
            State::Running => {
                if let Ok(bridge) = Bridge::connect(&socket) {
                    return Ok(Some(Found { bridge, was_frozen }));
                }
                if !waydroid::bridge_is_installed() {
                    return Err(
                        "APKLander isn't set up in Android yet. Run: sudo apklander-setup install".into()
                    );
                }
            }
            State::Frozen => {
                waydroid::unfreeze()?;
                was_frozen = true;
            }
            State::NotDownloaded => return Err(NOT_DOWNLOADED.into()),
            State::Unreachable(error) if begin.elapsed() > RESTART_LIMIT => return Err(error.into()),
            State::Busy | State::Unreachable(_) => {}
            State::Stopped if !start => return Ok(None),
            State::Stopped => match &session {
                None => session = Some(waydroid::start()?),
                Some(session) if session.is_finished() => {
                    return Err(
                        "Waydroid couldn't start Android. To see why, run: waydroid session start".into()
                    );
                }
                Some(_) => {}
            },
        }
        thread::sleep(POLL_INTERVAL);
    }
    Err("Android is running, but APKLander's part in it isn't. Restarting the computer may help".into())
}
