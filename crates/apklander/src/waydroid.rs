// SPDX-License-Identifier: GPL-3.0-or-later
//! Talking to Waydroid itself.

use std::{
    collections::HashMap,
    env, fs,
    path::{Path, PathBuf},
    process::{self, Stdio},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::Duration,
};

use zbus::{
    blocking::{Connection, MessageIterator, Proxy, fdo::DBusProxy},
    proxy::MethodFlags,
    zvariant::DynamicDeserialize,
    zvariant::OwnedObjectPath,
};

use crate::{Result, dbus::Reply};

/// Where `apklander-setup` puts the file that starts the bridge inside Android.
const BRIDGE_SERVICE: &str = "/var/lib/waydroid/overlay/system/etc/init/apklander.rc";

/// The name of Waydroid's service on the system bus, and the part of it that downloads Android.
const SERVICE: &str = "id.waydro.Container";
const INITIALIZER: &str = "/Initializer";

const SYSTEMD: &str = "org.freedesktop.systemd1";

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

/// Whether Waydroid has an Android. Its service knows that too, but only answers once it has started.
pub fn is_downloaded() -> bool {
    Path::new("/var/lib/waydroid/waydroid_base.prop").exists()
}

/// Why Waydroid couldn't start Android, as far as that's visible from here.
pub fn why_not_started() -> &'static str {
    // On Arch, an update removes the drivers of the running kernel. Those that weren't needed until then, such as the
    // ones for Waydroid's network, can't be loaded any more.
    let drivers = Path::new("/usr/lib/modules");
    let release = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    if drivers.exists() && !drivers.join(release.trim()).exists() {
        return "Linux was updated since this computer started. Restart it, so that Android can start";
    }
    // Waydroid gives Android this socket, and doesn't start without it.
    let folder = env::var_os("PULSE_RUNTIME_PATH").map(PathBuf::from);
    let folder = folder.or_else(|| Some(PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?).join("pulse")));
    if folder.is_some_and(|folder| !folder.join("native").exists()) {
        return "Android needs a sound service, and none is running. If pipewire-pulse or pulseaudio was just installed, \
                log out and in again. Otherwise install one of them";
    }
    "Waydroid couldn't start Android. To see why, run: waydroid session start"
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
    let mut session = process::Command::new("waydroid");
    if let Err(error) = replace_helpers(&mut session) {
        eprintln!("apklander: can't turn off Waydroid's clipboard and notifications: {error}");
    }
    let mut session = session
        .args(["session", "start"])
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("can't run waydroid: {e}"))?;
    Ok(thread::spawn(move || drop(session.wait())))
}

const HELPERS: &str = "\
try:
    from tools.services import notification_manager
    notification_manager.start = lambda *args: None
    notification_manager.stop = lambda *args: None
except Exception as error:
    print(\"apklander: can't turn off Waydroid's notifications:\", error)
raise ImportError('APKLander shares the clipboard itself')
";

/// Waydroid gives Android the clipboard whenever anything in it asks, and shows notifications that can't open our
/// windows. It has no setting for either. It does without the clipboard if it can't load the library for it, and loads
/// that before it starts anything.
fn replace_helpers(waydroid: &mut process::Command) -> Result<()> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR isn't set")?;
    let folder = Path::new(&runtime).join("apklander/python");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("pyclip.py"), HELPERS)?;
    let mut paths = folder.into_os_string();
    if let Some(others) = std::env::var_os("PYTHONPATH").filter(|others| !others.is_empty()) {
        paths.push(":");
        paths.push(others);
    }
    waydroid.env("PYTHONPATH", paths);
    Ok(())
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
    Proxy::new(&bus, SERVICE, "/ContainerManager", "id.waydro.ContainerManager")
}

/// Calls a method without starting Waydroid's service.
fn call<T: for<'a> DynamicDeserialize<'a>>(container: &Proxy, method: &str) -> zbus::Result<T> {
    call_with(container, method, &())
}

fn call_with<T: for<'a> DynamicDeserialize<'a>>(
    container: &Proxy,
    method: &str,
    arguments: &(impl serde::Serialize + zbus::zvariant::DynamicType),
) -> zbus::Result<T> {
    let answer = container.call_with_flags(method, MethodFlags::NoAutoStart.into(), arguments)?;
    answer.ok_or(zbus::Error::InvalidReply)
}

fn is_not_downloaded(error: &zbus::Error) -> bool {
    matches!(error, zbus::Error::MethodError(_, Some(message), _) if message.contains("is not initialized"))
}

/// Where distributions put images of their own. Waydroid doesn't replace those.
const FIXED_IMAGES: [&str; 2] = ["/etc/waydroid-extra/images", "/usr/share/waydroid-extra/images"];

/// Room for the download, which is deleted afterwards, and for the new image being larger.
const SPACE_NEEDED: u64 = 3_000_000_000;

/// Whether Android could be replaced with another version.
pub fn check_replaceable() -> Result<()> {
    if let Some(folder) = FIXED_IMAGES.iter().find(|folder| Path::new(folder).exists()) {
        return Err(format!("Android comes from {folder} on this computer, so it can't be replaced").into());
    }
    check_space()
}

fn check_space() -> Result<()> {
    // Waydroid only creates its folder with the first download.
    let disk = rustix::fs::statvfs("/var/lib/waydroid").or_else(|_| rustix::fs::statvfs("/var/lib"))?;
    if disk.f_bavail * disk.f_frsize < SPACE_NEEDED {
        return Err("This needs 3 GB of free space on the disk with /var/lib/waydroid".into());
    }
    Ok(())
}

/// Downloads Android for the first time, and puts our part into it.
pub fn download_android(google: bool, on_progress: impl Fn(u32)) -> Result<()> {
    check_space()?;
    run_initializer(google, on_progress)?;
    if bridge_is_installed() { Ok(()) } else { set_up() }
}

/// Replaces Android with the version that has Google's apps, or with the one that doesn't. Apps and data stay. This
/// stops Android, and nobody may start it before this has ended, which can take many minutes.
pub fn replace_android(google: bool, on_progress: impl Fn(u32)) -> Result<()> {
    container()?.call::<_, _, ()>("Stop", &true).map_err(|error| format!("can't stop Android: {error}"))?;
    run_initializer(google, on_progress)
}

/// Waydroid's service does the work and has the rights for it.
fn run_initializer(google: bool, on_progress: impl Fn(u32)) -> Result<()> {
    // Everything the service says from now on, in order.
    let bus = Connection::system()?;
    let messages = MessageIterator::from(&bus);
    let rules = DBusProxy::new(&bus)?;
    rules.add_match_rule(
        format!("type='signal',sender='{SERVICE}',path='{INITIALIZER}'").as_str().try_into()?,
    )?;
    rules.add_match_rule(
        format!("type='signal',member='NameOwnerChanged',arg0='{SERVICE}'").as_str().try_into()?,
    )?;
    let channel = |name| format!("https://ota.waydro.id/{name}");
    let wanted = HashMap::from([
        ("system_channel", channel("system")),
        ("vendor_channel", channel("vendor")),
        ("system_type", if google { "GAPPS" } else { "VANILLA" }.into()),
    ]);
    // With Waydroid's own servers, this doesn't need a password, except on Fedora.
    let initializer = Proxy::new(&bus, SERVICE, INITIALIZER, "id.waydro.Initializer")?;
    initializer.call::<_, _, ()>("Init", &wanted).map_err(|error| match error {
        zbus::Error::MethodError(name, ..) if name.ends_with(".PermissionError") => {
            let (system, vendor) = (channel("system"), channel("vendor"));
            let version = if google { " -s GAPPS" } else { "" };
            format!(
                "This download needs the password of an administrator. If nothing asks you for it, run: \
                 sudo waydroid init -c {system} -v {vendor}{version}"
            )
        }
        error => error.to_string(),
    })?;

    let mut last_line = String::new();
    let mut total = None;
    for message in messages {
        let message = message?;
        let header = message.header();
        match header.member().map(|member| member.as_str()) {
            Some("ProgressChanged") => {
                let text: String = message.body().deserialize()?;
                let progress = downloaded(&text);
                if let Some((done, size)) = progress
                    && *total.get_or_insert(size) == size
                {
                    on_progress((done * 100.0 / size).clamp(0.0, 100.0) as u32);
                } else if let Some(line) = text.trim().lines().last() {
                    // It checks and unpacks the file, and then does the same with a second one that is much smaller.
                    if total.is_some() {
                        on_progress(100);
                    }
                    if progress.is_none() {
                        last_line = line.to_owned();
                    }
                }
            }
            Some("Finished") => return Ok(()),
            Some("Interrupted") => {
                eprintln!("apklander: Waydroid couldn't download Android: {last_line}");
                return Err(
                    "The download was interrupted. Check the internet connection and try again".into()
                );
            }
            Some("NameOwnerChanged") => {
                // This may also have started it, and then there is a new owner.
                let (_, _, new_owner): (String, String, String) = message.body().deserialize()?;
                if new_owner.is_empty() {
                    return Err("Waydroid's service has stopped. Try again".into());
                }
            }
            _ => {}
        }
    }
    Err("lost the connection to Waydroid's service".into())
}

/// Reads a line like "[Downloading] 12.3 MB/1191.4 MB    2.1 MB/s(approx.)".
fn downloaded(text: &str) -> Option<(f64, f64)> {
    let (done, rest) = text.trim().strip_prefix("[Downloading]")?.split_once("MB/")?;
    let (size, _) = rest.split_once("MB")?;
    Some((done.trim().parse().ok()?, size.trim().parse().ok().filter(|size| *size > 0.0)?))
}

/// What Android does with the CPU right now.
pub struct Use {
    /// How many cores it may use at the moment, whatever the settings say.
    pub allowed: usize,
    /// Computing time since Android started, in microseconds. Two cores busy for a second add two seconds.
    pub used: u64,
    pub is_frozen: bool,
    /// Bytes in the computer's memory, and in swap.
    pub memory: u64,
    pub swap: u64,
}

/// `None` if Android isn't running, or if Linux doesn't tell.
pub fn measure() -> Option<Use> {
    let read = |file| fs::read_to_string(format!("{GROUP}/{file}")).ok();
    let field = |text: &str, name| {
        text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(' ')?.parse::<u64>().ok())
    };
    let used = field(&read("cpu.stat")?, "usage_usec")?;
    let allowed = read("cpuset.cpus.effective").map_or(0, |list| count(&list));
    let bytes = |file| read(file).and_then(|text| text.trim().parse().ok()).unwrap_or(0);
    Some(Use {
        allowed: if allowed == 0 { cores() } else { allowed },
        used,
        is_frozen: read("cgroup.events").and_then(|events| field(&events, "frozen")) == Some(1),
        memory: bytes("memory.current"),
        swap: bytes("memory.swap.current"),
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
    let unit = format!("apklander-cores@{cores}.service");
    start_service(&unit, "apklander-cores@.service", true)?;
    for _ in 0..50 {
        if is_done()? {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!("{unit} didn't work. Its messages are in the system log").into())
}

/// Moves Android's memory to swap, as long as it's frozen. Returns before that is done. If nobody has asked for this
/// just now, a question for a password would come out of nowhere.
pub fn free_memory(may_ask: bool) -> Result<()> {
    const UNIT: &str = "apklander-hibernate.service";
    start_service(UNIT, UNIT, may_ask)
        .map_err(|error| format!("can't move Android's memory to swap: {error}").into())
}

pub fn stop() -> Result<()> {
    // Its own process for the session ends too.
    call_with::<()>(&container()?, "Stop", &(true,))
        .map_err(|error| format!("can't stop Android: {error}"))?;
    Ok(())
}

/// Puts our part into Android, and what runs ARM apps. That can include a download, so it can take minutes.
pub fn set_up() -> Result<()> {
    const UNIT: &str = "apklander-setup.service";
    start_service(UNIT, UNIT, true).map_err(|error| {
        format!("APKLander isn't set up in Android yet, and {error}. Run: sudo apklander-setup install")
    })?;
    loop {
        thread::sleep(Duration::from_millis(200));
        match unit(UNIT)?.get_property::<String>("ActiveState")?.as_str() {
            "active" | "activating" | "reloading" | "deactivating" => {}
            "inactive" if bridge_is_installed() => return Ok(()),
            _ => {
                return Err(
                    "APKLander couldn't be set up in Android. To see why, run: journalctl -u apklander-setup"
                        .into(),
                );
            }
        }
    }
}

/// Whether a service of this computer downloads Android by itself, like the one of the NixOS module, or is about to.
pub fn is_downloading() -> bool {
    let check = || -> Result<bool> {
        let unit = unit("apklander-download.service")?;
        // It waits for the network first.
        let (job, _): (u32, OwnedObjectPath) = unit.get_property("Job")?;
        let state: String = unit.get_property("ActiveState")?;
        Ok(job != 0 || ["active", "activating"].contains(&&*state))
    };
    check().unwrap_or(false)
}

fn systemd() -> zbus::Result<Proxy<'static>> {
    let manager = "org.freedesktop.systemd1.Manager";
    Proxy::new(&Connection::system()?, SYSTEMD, "/org/freedesktop/systemd1", manager)
}

/// Units that don't exist are "inactive".
fn unit(name: &str) -> zbus::Result<Proxy<'static>> {
    let path: OwnedObjectPath = systemd()?.call("LoadUnit", &name)?;
    Proxy::new(&Connection::system()?, SYSTEMD, path, "org.freedesktop.systemd1.Unit")
}

/// Starts one of our services that run as root. `file` is the name of its file.
fn start_service(unit: &str, file: &str, may_ask: bool) -> Result<()> {
    let systemd = systemd()?;
    // Otherwise it would ask for a password first and only then say that the service doesn't exist.
    systemd
        .call_method("GetUnitFileState", &file)
        .map_err(|_| format!("the service for that, {file}, isn't installed"))?;
    let flags = if may_ask { MethodFlags::AllowInteractiveAuth.into() } else { Default::default() };
    systemd.call_with_flags::<_, _, OwnedObjectPath>("StartUnit", flags, &(unit, "replace")).map_err(
        |error| match error {
            zbus::Error::MethodError(name, message, _) => message.unwrap_or_else(|| name.to_string()),
            error => error.to_string(),
        },
    )?;
    Ok(())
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
    fn reads_download_progress() {
        let line = "\r[Downloading]  297.75 MB/1191.0 MB    12.31 MB/s(approx.) ";
        assert_eq!(downloaded(line), Some((297.75, 1191.0)));
        assert_eq!(downloaded("[12:00:00] Validating system image\n"), None);
        assert_eq!(downloaded("[Downloading] 0.0 MB/0.0 MB"), None);
    }

    #[test]
    fn counts_cores() {
        assert_eq!(["", "\n", "0", "0-7\n", "0-3,6,8-9"].map(count), [0, 0, 1, 8, 7]);
    }
}
