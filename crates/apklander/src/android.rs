// SPDX-License-Identifier: GPL-3.0-or-later
//! Starting Android and finding the bridge in it.

use std::{
    error::Error,
    fmt,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use crate::{
    Result,
    bridge::Bridge,
    config::Config,
    dbus::{Command, Queue},
    waydroid::{self, DownloadWatch, State},
};

const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// The first start after an update can take minutes on a slow computer.
const START_LIMIT: Duration = Duration::from_secs(300);

/// Restarting Waydroid's service takes a moment.
const RESTART_LIMIT: Duration = Duration::from_secs(20);

const DOWNLOAD_INTERVAL: Duration = Duration::from_secs(2);

/// Whether a thread is waiting for Android to be downloaded, maybe by someone else.
static IS_WAITING: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
struct NotDownloaded;

impl fmt::Display for NotDownloaded {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(NOT_DOWNLOADED)
    }
}

impl Error for NotDownloaded {}

pub const NOT_DOWNLOADED: &str =
    "Android isn't downloaded yet. APKLander's settings can do that, and so can: apklander download";

pub struct Found {
    pub bridge: Bridge,
    /// Android had to be woken up for this.
    pub was_frozen: bool,
}

/// What `Command::Android` reports.
pub enum Outcome {
    Found(Found),
    /// Android isn't running and wasn't to be started.
    Stopped,
    NotDownloaded,
    /// A service of this computer is downloading it. An earlier daemon may have started that.
    Downloading,
    Failed(String),
}

/// Looks for the bridge in another thread, because Android takes a while to start.
pub fn find(start: bool, queue: Queue) {
    thread::spawn(move || {
        let outcome = match wait_for_bridge(start) {
            Ok(Some(found)) => Outcome::Found(found),
            Ok(None) => Outcome::Stopped,
            Err(error) if !error.is::<NotDownloaded>() => Outcome::Failed(error.to_string()),
            Err(_) if waydroid::is_downloading() => Outcome::Downloading,
            Err(_) => Outcome::NotDownloaded,
        };
        // The first download can still be going on at login. Android then starts once it's done. It also does that if
        // someone downloads it without us.
        let is_missing = start && matches!(outcome, Outcome::Downloading | Outcome::NotDownloaded);
        queue.push(Command::Android(outcome));
        if is_missing && !IS_WAITING.swap(true, Ordering::Relaxed) {
            wait_for_download(&queue);
            IS_WAITING.store(false, Ordering::Relaxed);
            queue.push(Command::Downloaded);
        }
    });
}

fn wait_for_download(queue: &Queue) {
    let mut watch = DownloadWatch::default();
    let mut was_downloading = waydroid::is_downloading();
    loop {
        thread::sleep(DOWNLOAD_INTERVAL);
        let is_downloading = waydroid::is_downloading();
        if !is_downloading && waydroid::is_downloaded() {
            return;
        }
        if is_downloading != was_downloading {
            was_downloading = is_downloading;
            let outcome = if is_downloading { Outcome::Downloading } else { Outcome::NotDownloaded };
            queue.push(Command::Android(outcome));
        }
        if is_downloading && let Some(download) = watch.look() {
            queue.push(Command::Progress { download, is_ours: false });
        }
    }
}

fn wait_for_bridge(start: bool) -> Result<Option<Found>> {
    let socket = waydroid::bridge_socket()?;
    let mut session = None;
    let mut was_frozen = false;
    let mut begin = Instant::now();
    while begin.elapsed() < START_LIMIT {
        match waydroid::state(start)? {
            State::Running => {
                if let Ok(bridge) = Bridge::connect(&socket) {
                    return Ok(Some(Found { bridge, was_frozen }));
                }
                if start && !waydroid::bridge_is_installed() {
                    waydroid::set_up()?;
                    return Err(
                        "Android was already running without APKLander's part in it, so it has to restart. \
                                Stop it with: apklander stop"
                            .into(),
                    );
                }
            }
            State::Frozen => {
                waydroid::unfreeze()?;
                was_frozen = true;
            }
            State::NotDownloaded => return Err(NotDownloaded.into()),
            State::Unreachable(error) if begin.elapsed() > RESTART_LIMIT => return Err(error.into()),
            State::Busy | State::Unreachable(_) => {}
            State::Stopped if !start => return Ok(None),
            State::Stopped => match &session {
                None => {
                    if !waydroid::bridge_is_installed() {
                        waydroid::set_up()?;
                        // That can take minutes.
                        begin = Instant::now();
                    }
                    // Someone else on this computer may have wanted something else. Apps also work without it.
                    if let Err(error) =
                        Config::load().and_then(|config| waydroid::limit_video(config.video_height()))
                    {
                        eprintln!("apklander: can't change the video quality of apps: {error}");
                    }
                    session = Some(waydroid::start()?);
                }
                Some(session) if session.is_finished() => return Err(waydroid::why_not_started().into()),
                Some(_) => {}
            },
        }
        thread::sleep(POLL_INTERVAL);
    }
    Err("Android is running, but APKLander's part in it isn't. Restarting the computer may help".into())
}
