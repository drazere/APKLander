// SPDX-License-Identifier: GPL-3.0-or-later
//! Talking to Waydroid itself.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    process::{self, Stdio},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Duration,
};

use zbus::{
    blocking::{Connection, Proxy},
    proxy::MethodFlags,
    zvariant::DynamicDeserialize,
};

use crate::{Result, dbus::Reply};

/// Where `apklander-setup` puts the file that starts the bridge inside Android.
const BRIDGE_SERVICE: &str = "/var/lib/waydroid/overlay/system/etc/init/apklander.rc";

/// The kernel's group for everything in Android.
const GROUP: &str = "/sys/fs/cgroup/lxc.payload.waydroid";

pub enum State {
    NotDownloaded,
    /// Waydroid's service doesn't answer. It may just be restarting. The text says what happened.
    Unreachable(String),
    Stopped,
    Running,
    Frozen,
    /// Starting or stopping.
    Busy,
}

/// Where the bridge listens. Android's `/data` is a normal folder on the host.
pub fn bridge_socket() -> Result<PathBuf> {
    if let Some(path) = custom_bridge() {
        return Ok(path);
    }
    Ok(data_home()?.join("waydroid/data/local/tmp/apklander/bridge.sock"))
}

/// For development: a bridge that wasn't started by Android.
fn custom_bridge() -> Option<PathBuf> {
    std::env::var_os("APKLANDER_BRIDGE").map(PathBuf::from)
}

pub fn bridge_is_installed() -> bool {
    custom_bridge().is_some() || Path::new(BRIDGE_SERVICE).exists()
}

/// The folder for the user's application data.
pub fn data_home() -> Result<PathBuf> {
    Ok(std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))
        .ok_or("can't find the home folder")?)
}

/// Starts Android. The thread ends when Waydroid's own process for this does, which is when Android stops.
pub fn start() -> Result<JoinHandle<()>> {
    let mut session = process::Command::new("waydroid")
        .args(["session", "start"])
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't run waydroid: {e}"))?;
    Ok(thread::spawn(move || drop(session.wait())))
}

/// With `wake_service`, Waydroid's service is started for this if it isn't running. Otherwise it's left alone, because
/// it may be in the middle of an update, and would come back with its old files.
pub fn state(wake_service: bool) -> Result<State> {
    let answer = match container()? {
        container if wake_service => container.call("GetSession", &()),
        container => call(&container, "GetSession"),
    };
    let session: HashMap<String, String> = match answer {
        Ok(session) => session,
        Err(error) if is_not_downloaded(&error) => return Ok(State::NotDownloaded),
        Err(error) => return Ok(State::Unreachable(format!("can't reach Waydroid's service: {error}"))),
    };
    let Some(state) = session.get("state") else {
        return Ok(State::Stopped);
    };
    let user = rustix::process::getuid().as_raw().to_string();
    if session.get("user_id").is_some_and(|id| *id != user) {
        return Err("someone else on this computer is using Android".into());
    }
    Ok(match state.as_str() {
        "STOPPED" => State::Stopped,
        "RUNNING" => State::Running,
        "FROZEN" => State::Frozen,
        _ => State::Busy,
    })
}

/// Waydroid freezes Android while none of its own windows are open. Does nothing if Android is running.
pub fn unfreeze() -> Result<()> {
    call::<()>(&container()?, "Unfreeze").map_err(|error| format!("can't wake Android up: {error}"))?;
    Ok(())
}

pub fn freeze() -> Result<()> {
    call::<()>(&container()?, "Freeze").map_err(|error| format!("can't freeze Android: {error}"))?;
    Ok(())
}

pub fn is_frozen() -> Result<bool> {
    Ok(matches!(state(false)?, State::Frozen))
}

fn container() -> zbus::Result<Proxy<'static>> {
    let bus = Connection::system()?;
    Proxy::new(&bus, "id.waydro.Container", "/ContainerManager", "id.waydro.ContainerManager")
}

/// Calls a method without starting Waydroid's service.
fn call<T: for<'a> DynamicDeserialize<'a>>(container: &Proxy, method: &str) -> zbus::Result<T> {
    let answer = container.call_with_flags(method, MethodFlags::NoAutoStart.into(), &())?;
    answer.ok_or(zbus::Error::InvalidReply)
}

fn is_not_downloaded(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::MethodError(_, Some(message), _) if message.contains("is not initialized"))
}

/// What Android does with the CPU right now.
pub struct CpuUse {
    /// How many cores it may use at the moment, whatever the settings say.
    pub allowed: usize,
    /// Computing time since Android started, in microseconds. Two cores busy for a second add two seconds.
    pub used: u64,
    pub is_frozen: bool,
}

/// `None` if Android isn't running, or if Linux doesn't tell.
pub fn cpu_use() -> Option<CpuUse> {
    let read = |file| fs::read_to_string(format!("{GROUP}/{file}")).ok();
    let field = |text: &str, name| {
        text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(' ')?.parse::<u64>().ok())
    };
    let used = field(&read("cpu.stat")?, "usage_usec")?;
    let allowed = read("cpuset.cpus.effective").map_or(0, |list| count(&list));
    Some(CpuUse {
        allowed: if allowed == 0 { cores() } else { allowed },
        used,
        is_frozen: read("cgroup.events").and_then(|events| field(&events, "frozen")) == Some(1),
    })
}

/// How many CPU cores this computer has.
pub fn cores() -> usize {
    fs::read_to_string("/sys/devices/system/cpu/online").map_or(0, |list| count(&list))
}

/// A thread that limits how many cores Android may use, in the order it was asked to. 0 means all of them.
pub fn core_limiter() -> mpsc::Sender<(usize, Option<Reply<()>>)> {
    let (sender, receiver) = mpsc::channel::<(usize, Option<Reply<()>>)>();
    thread::spawn(move || {
        for (cores, reply) in receiver {
            let result =
                limit_cores(cores).map_err(|error| format!("Can't limit Android's CPU cores: {error}"));
            if let Err(error) = &result {
                eprintln!("apklander: {error}");
            }
            if let Some(reply) = reply {
                // Whoever asked may have stopped waiting.
                let _ = reply.try_send(result);
            }
        }
    });
    sender
}

/// Only root can do this, so it's a small service of its own. The desktop may ask for a password.
fn limit_cores(cores: usize) -> Result<()> {
    let is_done = || {
        // Without a limit, this is either empty or a list of all cores.
        let allowed = fs::read_to_string(format!("{GROUP}/cpuset.cpus")).map(|list| count(&list));
        allowed.map(|count| count == cores || cores == 0 && count >= self::cores())
    };
    match is_done() {
        Ok(true) => return Ok(()),
        // Nothing can be limited here, so nothing is.
        Err(_) if cores == 0 => return Ok(()),
        result => result.map_err(|e| format!("this computer's control groups don't allow it: {e}"))?,
    };
    let systemd = Proxy::new(
        &Connection::system()?,
        "org.freedesktop.systemd1",
        "/org/freedesktop/systemd1",
        "org.freedesktop.systemd1.Manager",
    )?;
    // Otherwise it would ask for a password first and only then say that the service doesn't exist.
    systemd
        .call_method("GetUnitFileState", &"apklander-cores@.service")
        .map_err(|_| "the service for that, apklander-cores@.service, isn't installed")?;
    let unit = format!("apklander-cores@{cores}.service");
    let ask = MethodFlags::AllowInteractiveAuth.into();
    systemd
        .call_with_flags::<_, _, zbus::zvariant::OwnedObjectPath>("StartUnit", ask, &(&unit, "replace"))
        .map_err(|error| match error {
        zbus::Error::MethodError(name, message, _) => message.unwrap_or_else(|| name.to_string()),
        error => error.to_string(),
    })?;
    for _ in 0..50 {
        if is_done()? {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!("{unit} didn't work. Its messages are in the system log").into())
}

/// How many numbers a list like "0-3,6" has.
fn count(list: &str) -> usize {
    let length = |part: &str| {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        Some(last.parse::<usize>().ok()?.checked_sub(first.parse().ok()?)? + 1)
    };
    list.trim().split(',').filter_map(length).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_cores() {
        assert_eq!(["", "\n", "0", "0-7\n", "0-3,6,8-9"].map(count), [0, 0, 1, 8, 7]);
    }
}
