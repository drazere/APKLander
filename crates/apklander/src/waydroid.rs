// SPDX-License-Identifier: GPL-3.0-or-later
//! Talking to Waydroid itself.

use std::{
    collections::{HashMap, VecDeque},
    env, fs,
    path::{Path, PathBuf},
    process::{self, Stdio},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use zbus::{
    blocking::{Connection, Proxy},
    proxy::MethodFlags,
    zvariant::DynamicDeserialize,
    zvariant::OwnedObjectPath,
};

use crate::{Result, dbus::Reply};

/// Where `apklander-setup` puts the file that starts the bridge inside Android.
const BRIDGE_SERVICE: &str = "/var/lib/waydroid/overlay/system/etc/init/apklander.rc";

/// Where `apklander-setup` puts the limit for videos, unless it's the one that Android has by itself.
const VIDEO_LIMIT: &str = "/var/lib/waydroid/overlay/vendor/etc/media_codecs_shaping.xml";

/// Decodes videos on the graphics chip. Only APKLander's version of Waydroid has it.
const CHIP_SERVICE: &str = "/var/lib/waydroid/overlay/vendor/bin/hw/android.hardware.media.c2-ffmpeg-service";

/// The newest release of APKLander's version of Waydroid, like in `apklander-setup`.
const FIXES_NUMBER: u32 = 3;
const FIXES_LISTS: &str = "https://drazere.github.io/waydroid/";

/// The name of Waydroid's service on the system bus.
const SERVICE: &str = "id.waydro.Container";

const SYSTEMD: &str = "org.freedesktop.systemd1";

/// The kernel's group for everything in Android.
pub const GROUP: &str = "/sys/fs/cgroup/lxc.payload.waydroid";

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

pub const KERNEL_REPLACED: &str =
    "Linux was updated since this computer started. Restart it, so that Android can start";

/// On Arch, an update removes the drivers of the running kernel. Those that weren't needed until then, such as the ones
/// for Waydroid's network, can't be loaded any more.
pub fn is_kernel_replaced() -> bool {
    let drivers = Path::new("/usr/lib/modules");
    let release = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    drivers.exists() && !drivers.join(release.trim()).exists()
}

pub const NO_SOUND: &str = "Android needs a sound service, and none is running. If pipewire-pulse or pulseaudio was \
                            just installed, log out and in again. Otherwise install one of them";

/// Waydroid gives Android the socket of the sound service, and doesn't start without it.
pub fn has_sound() -> bool {
    let folder = env::var_os("PULSE_RUNTIME_PATH").map(PathBuf::from);
    let folder = folder.or_else(|| Some(PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?).join("pulse")));
    folder.is_none_or(|folder| folder.join("native").exists())
}

/// Which Waydroid people want. APKLander's has the same Android as the original, with some fixed files on top, which
/// come from github.com/drazere/waydroid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Version {
    Apklander,
    Original,
}

impl Version {
    pub fn name(self) -> &'static str {
        match self {
            Self::Apklander => "apklander",
            Self::Original => "original",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Apklander, Self::Original].into_iter().find(|version| version.name() == name)
    }
}

/// Which Android Waydroid has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Downloaded {
    pub version: Version,
    /// Whether it's the one with Google's apps.
    pub google: bool,
}

/// `None` before the first download.
pub fn downloaded() -> Option<Downloaded> {
    is_downloaded().then(|| which(&fs::read_to_string("/var/lib/waydroid/waydroid.cfg").unwrap_or_default()))
}

/// Whether this is an older release of APKLander's version of Waydroid. Only a download brings the newest one.
pub fn has_old_fixes() -> bool {
    is_downloaded() && are_old(&fs::read_to_string("/var/lib/waydroid/waydroid.cfg").unwrap_or_default())
}

fn are_old(config: &str) -> bool {
    let number = list_of(config).strip_prefix(FIXES_LISTS).and_then(|rest| rest.split_once('/'));
    number.and_then(|(number, _)| number.parse::<u32>().ok()).is_some_and(|number| number < FIXES_NUMBER)
}

/// Waydroid remembers the list that Android came from. `apklander-setup` also looks at that.
fn list_of(config: &str) -> &str {
    let list =
        config.lines().find_map(|line| line.strip_prefix("system_ota")?.trim_start().strip_prefix('='));
    list.unwrap_or_default().trim()
}

fn which(config: &str) -> Downloaded {
    let list = list_of(config);
    Downloaded {
        version: match list.starts_with(FIXES_LISTS) {
            true => Version::Apklander,
            false => Version::Original,
        },
        google: list.ends_with("/GAPPS.json"),
    }
}

/// What runs ARM apps on other processors, if Android has that.
pub fn arm_translator() -> Option<String> {
    let properties = fs::read_to_string("/var/lib/waydroid/waydroid_base.prop").ok()?;
    let name = properties.lines().find_map(|line| line.strip_prefix("ro.dalvik.vm.native.bridge="))?.trim();
    (!["", "0"].contains(&name)).then(|| name.trim_end_matches(".so").to_owned())
}

/// Free bytes for Android itself or for its apps and their files, whichever has less. They can be on different disks.
pub fn free_space() -> Result<u64> {
    let free = |folder: &Path| rustix::fs::statvfs(folder).map(|disk| disk.f_bavail * disk.f_frsize);
    let system = free(Path::new("/var/lib/waydroid"))?;
    // Only exists once Android has started.
    Ok(free(&data_home()?.join("waydroid")).map_or(system, |apps| apps.min(system)))
}

/// Why Waydroid couldn't start Android, as far as that's visible from here.
pub fn why_not_started() -> &'static str {
    if is_kernel_replaced() {
        return KERNEL_REPLACED;
    }
    if !has_sound() {
        return NO_SOUND;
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

/// Whether Android could be replaced with another version.
pub fn check_replaceable() -> Result<()> {
    match FIXED_IMAGES.iter().find(|folder| Path::new(folder).exists()) {
        Some(folder) => {
            Err(format!("Android comes from {folder} on this computer, so it can't be replaced").into())
        }
        None => Ok(()),
    }
}

/// Whether Android could be replaced with the one that has Google's apps, or with the one that doesn't.
pub fn check_google_replaceable() -> Result<()> {
    check_replaceable()?;
    // For the download, which is deleted afterwards, and for the new image being larger.
    check_space(3_000_000_000)
}

/// Where a download that isn't complete waits for the next try.
const DOWNLOADS: &str = "/var/lib/waydroid/apklander-download";

fn check_space(needed: u64) -> Result<()> {
    // Waydroid only creates its folder with the first download.
    let disk = rustix::fs::statvfs("/var/lib/waydroid").or_else(|_| rustix::fs::statvfs("/var/lib"))?;
    let files = fs::read_dir(DOWNLOADS).into_iter().flatten().flatten();
    let arrived: u64 = files.filter_map(|file| Some(file.metadata().ok()?.len())).sum();
    if disk.f_bavail * disk.f_frsize + arrived < needed {
        let needed = needed as f64 / 1e9;
        return Err(format!("This needs {needed} GB of free space on the disk with /var/lib/waydroid").into());
    }
    Ok(())
}

/// Downloads Android for the first time, and puts our part into it.
pub fn download_android(wanted: Downloaded, on_progress: impl Fn(Download)) -> Result<()> {
    // Images of the computer's own are used as they are.
    if !FIXED_IMAGES.iter().any(|folder| Path::new(folder).exists()) {
        check_space(if wanted.google { 4_500_000_000 } else { 3_500_000_000 })?;
    }
    fetch(wanted, on_progress)?;
    if bridge_is_installed() { Ok(()) } else { set_up() }
}

/// Replaces Android with another one. Apps and data stay. This stops Android, and nobody may start it before this has
/// ended, which can take many minutes.
pub fn replace_android(wanted: Downloaded, on_progress: impl Fn(Download)) -> Result<()> {
    container()?.call::<_, _, ()>("Stop", &true).map_err(|error| format!("can't stop Android: {error}"))?;
    fetch(wanted, on_progress)
}

/// How much of Android has arrived, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Download {
    pub done: u64,
    pub total: u64,
    /// On average over the last seconds. 0 if nothing arrives.
    pub per_second: u64,
}

/// Follows a download, whoever has started it.
#[derive(Default)]
pub struct DownloadWatch {
    /// What had arrived at some times in the last seconds.
    samples: VecDeque<(Instant, u64)>,
}

impl DownloadWatch {
    /// `None` if nothing is known about it, or not yet.
    pub fn look(&mut self) -> Option<Download> {
        let (done, total) = arrived(&fs::read_to_string("/run/apklander/download").ok()?)?;
        Some(Download { done, total, per_second: self.speed(Instant::now(), done) })
    }

    fn speed(&mut self, now: Instant, done: u64) -> u64 {
        const TIME: Duration = Duration::from_secs(15);
        // Damaged files are downloaded again.
        if self.samples.back().is_some_and(|(_, before)| *before > done) {
            self.samples.clear();
        }
        self.samples.push_back((now, done));
        while self.samples.get(1).is_some_and(|(time, _)| now - *time >= TIME) {
            self.samples.pop_front();
        }
        let (time, before) = self.samples[0];
        ((done - before) as f64 / (now - time).as_secs_f64().max(1.0)) as u64
    }
}

/// Reads what `apklander-setup download` says about itself: the bytes of finished files and of all, and the file that
/// is arriving. Returns how many bytes are done, and all.
fn arrived(text: &str) -> Option<(u64, u64)> {
    let (numbers, file) = text.split_once('\n')?;
    let (finished, total) = numbers.split_once(' ')?;
    let total = total.parse().ok().filter(|total| *total > 0)?;
    let part = fs::metadata(file.trim_end()).map_or(0, |file| file.len());
    Some(((finished.parse::<u64>().ok()? + part).min(total), total))
}

/// Our own service downloads it, because that needs root.
fn fetch(wanted: Downloaded, on_progress: impl Fn(Download)) -> Result<()> {
    let version = format!("{}-{}", wanted.version.name(), if wanted.google { "gapps" } else { "vanilla" });
    let name = format!("apklander-download@{version}.service");
    // On Fedora, this asks for the password of an administrator.
    start_service(&name, "apklander-download@.service", true).map_err(|error| {
        let error = error.to_string();
        let error = error.trim_end_matches('.');
        // Android runs again after this, and then the script refuses to replace it.
        let stop = if is_downloaded() { "apklander stop && " } else { "" };
        format!("Can't download Android: {error}. Run: {stop}sudo apklander-setup download {version}")
    })?;
    let mut watch = DownloadWatch::default();
    loop {
        thread::sleep(Duration::from_millis(500));
        if let Some(download) = watch.look() {
            on_progress(download);
        }
        let unit = unit(&name)?;
        let (job, _): (u32, OwnedObjectPath) = unit.get_property("Job")?;
        let state: String = unit.get_property("ActiveState")?;
        match state.as_str() {
            _ if job != 0 => {}
            "active" | "activating" | "reloading" | "deactivating" => {}
            "inactive" if is_downloaded() => return Ok(()),
            _ => {
                let service = Proxy::new(
                    &Connection::system()?,
                    SYSTEMD,
                    unit.path().to_owned(),
                    "org.freedesktop.systemd1.Service",
                )?;
                return Err(match service.get_property::<i32>("ExecMainStatus")? {
                    3 => {
                        "The download has stopped, because its servers can't be reached. Check the internet \
                          connection and try again. It goes on where it has stopped"
                            .into()
                    }
                    4 => "Waydroid has a newer Android than the one that APKLander's version is for, so it stays \
                          the original. That changes with one of the next versions of APKLander"
                        .into(),
                    5 => "There isn't enough free space on the disk with /var/lib/waydroid".into(),
                    _ => format!("Android couldn't be downloaded. To see why, run: journalctl -u {name}")
                        .into(),
                });
            }
        }
    }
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

/// What only root can limit.
pub enum Limit {
    /// 0 means all of them.
    Cores(usize),
    Video(Videos),
}

/// Which videos apps may play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Videos {
    pub height: u32,
    /// Whether the graphics chip decodes them, if Android can do that.
    pub on_chip: bool,
}

/// A thread that sets limits in the order it was asked to.
pub fn limiter() -> mpsc::Sender<(Limit, Option<Reply<()>>)> {
    let (sender, receiver) = mpsc::channel::<(Limit, Option<Reply<()>>)>();
    thread::spawn(move || {
        for (limit, reply) in receiver {
            let result = match limit {
                Limit::Cores(cores) => {
                    limit_cores(cores).map_err(|error| format!("Can't limit Android's CPU cores: {error}"))
                }
                Limit::Video(videos) => limit_video(videos)
                    .map_err(|error| format!("Can't change the video quality of apps: {error}")),
            };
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

/// Android only sees this when it starts. Before our part is in Android there is nothing to do, because each start of
/// Android asks for this again.
pub fn limit_video(videos: Videos) -> Result<()> {
    let wanted = video_marker(videos, Path::new(CHIP_SERVICE).exists());
    if !Path::new(BRIDGE_SERVICE).exists() || video_limit() == wanted {
        return Ok(());
    }
    let how = if videos.on_chip { "" } else { "-processor" };
    let unit = format!("apklander-video@{}{how}.service", videos.height);
    start_service(&unit, "apklander-video@.service", true)?;
    for _ in 0..50 {
        if video_limit() == wanted {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err(format!("{unit} didn't work. Its messages are in the system log").into())
}

/// What `apklander-setup` writes down about the limit that is there.
fn video_limit() -> String {
    let file = fs::read_to_string(VIDEO_LIMIT).unwrap_or_default();
    let marker = file.split_once("<!-- apklander-video ").and_then(|(_, rest)| rest.split_once(" -->"));
    marker.map_or("1080", |(marker, _)| marker).to_owned()
}

/// What it should write down. 1080p is what Android has by itself.
fn video_marker(videos: Videos, has_chip_decoder: bool) -> String {
    match (videos, has_chip_decoder) {
        (Videos { height, on_chip: false }, true) => format!("{height} processor"),
        (Videos { height: 1080, .. }, _) => "1080".into(),
        (Videos { height, .. }, true) => format!("{height} chip"),
        (Videos { height, .. }, false) => height.to_string(),
    }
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

/// Takes memory back from the awake Android. `what` is for the service. Returns before that is done.
pub fn shrink(what: &str) -> Result<()> {
    start_service(&format!("apklander-shrink@{what}.service"), "apklander-shrink@.service", false)
        .map_err(|error| format!("can't take back memory that Android doesn't use: {error}").into())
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

/// Whether a service of this computer downloads Android, or is about to. It's the one that the daemon starts, which goes
/// on without it, or the one of the NixOS module.
pub fn is_downloading() -> bool {
    /// Name, description, three states, the unit it follows, path, and the number, kind and path of its job.
    type Unit =
        (String, String, String, String, String, String, OwnedObjectPath, u32, String, OwnedObjectPath);
    let check = || -> zbus::Result<bool> {
        let names: &[&str] = &["apklander-download.service", "apklander-download@*.service"];
        let states: &[&str] = &[];
        let units: Vec<Unit> = systemd()?.call("ListUnitsByPatterns", &(states, names))?;
        // Before it starts, it waits for the network.
        Ok(units.iter().any(|unit| unit.7 != 0 || ["active", "activating"].contains(&unit.3.as_str())))
    };
    check().unwrap_or_else(|error| {
        eprintln!("apklander: can't ask whether Android is being downloaded: {error}");
        false
    })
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
    fn reads_what_has_arrived() {
        assert_eq!(arrived("190 1381\n/nowhere/file\n"), Some((190, 1381)));
        assert_eq!(arrived("1381 1381\n\n"), Some((1381, 1381)));
        assert_eq!(arrived("0 0\n\n"), None);
        assert_eq!(arrived(""), None);
        let file = std::env::temp_dir().join(format!("apklander-arrived-{}", process::id()));
        fs::write(&file, [0; 100]).unwrap();
        assert_eq!(arrived(&format!("190 1381\n{}\n", file.display())), Some((290, 1381)));
        assert_eq!(arrived(&format!("190 200\n{}\n", file.display())), Some((200, 200)));
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn measures_the_speed_of_a_download() {
        let start = Instant::now();
        let mut watch = DownloadWatch::default();
        let mut speed = |seconds, done| watch.speed(start + Duration::from_secs(seconds), done);
        // What was there before doesn't count.
        assert_eq!(speed(0, 5000), 0);
        assert_eq!(speed(1, 6000), 1000);
        assert_eq!(speed(10, 15000), 1000);
        // Only the last seconds count.
        assert_eq!(speed(30, 15000), 0);
        assert_eq!(speed(32, 0), 0);
        assert_eq!(speed(34, 4000), 2000);
    }

    #[test]
    fn knows_which_android_it_is() {
        let config =
            |list: &str| which(&format!("[waydroid]\nsystem_ota = {list}\nvendor_ota = x/GAPPS.json\n"));
        let original = "https://ota.waydro.id/system/lineage/waydroid_x86_64";
        let ours = "https://drazere.github.io/waydroid/1/system/lineage/waydroid_x86_64";
        let is = |version, google| Downloaded { version, google };
        assert_eq!(config(&format!("{original}/GAPPS.json")), is(Version::Original, true));
        assert_eq!(config(&format!("{ours}/GAPPS.json")), is(Version::Apklander, true));
        assert_eq!(config(&format!("{ours}/VANILLA.json")), is(Version::Apklander, false));
        // With images of the computer's own.
        assert_eq!(config("None"), is(Version::Original, false));
        assert_eq!(which(""), is(Version::Original, false));
    }

    #[test]
    fn knows_old_fixes() {
        let old = |list: &str| are_old(&format!("[waydroid]\nsystem_ota = {list}/GAPPS.json\n"));
        assert!(old("https://drazere.github.io/waydroid/2/system/lineage/waydroid_x86_64"));
        assert!(!old(&format!("{FIXES_LISTS}{FIXES_NUMBER}/system/lineage/waydroid_x86_64")));
        assert!(!old("https://ota.waydro.id/system/lineage/waydroid_x86_64"));
        assert!(!are_old(""));
    }

    #[test]
    fn knows_the_limit_for_videos() {
        let marker = |height, on_chip, has_decoder| video_marker(Videos { height, on_chip }, has_decoder);
        assert_eq!(marker(1080, true, true), "1080");
        assert_eq!(marker(1080, false, true), "1080 processor");
        assert_eq!(marker(2160, true, true), "2160 chip");
        assert_eq!(marker(2160, false, true), "2160 processor");
        // Without that decoder, it makes no difference.
        assert_eq!(marker(1080, false, false), "1080");
        assert_eq!(marker(1440, true, false), "1440");
        assert_eq!(marker(1440, false, false), "1440");
    }

    #[test]
    fn counts_cores() {
        assert_eq!(["", "\n", "0", "0-7\n", "0-3,6,8-9"].map(count), [0, 0, 1, 8, 7]);
    }
}
