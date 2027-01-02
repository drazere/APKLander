// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon's D-Bus interface, and the client side that the CLI uses.

use std::{
    collections::HashMap,
    fs::File,
    io::Write,
    os::fd::{AsFd, BorrowedFd, OwnedFd},
    sync::{Arc, mpsc},
    time::Duration,
};

use async_channel::Sender;
use rustix::event::{EventfdFlags, eventfd};
use zbus::{
    blocking, fdo, interface,
    object_server::SignalEmitter,
    proxy::MethodFlags,
    zvariant::{self, OwnedValue},
};

use crate::{
    Result, android,
    config::Value,
    desktop::Setting,
    launcher::App,
    media::Wish,
    notifications::Reaction,
    packages::{self, Known, Package, Running},
    protocol::{AppAction, AppFile, Extra, Installed},
    waydroid::{self, Download, Version},
};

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
    /// What is installed and can be turned off, and whether it's on.
    Packages {
        reply: Reply<Vec<(Package, bool)>>,
    },
    SetEnabled {
        packages: Vec<String>,
        enabled: bool,
        reply: Reply<()>,
    },
    Known {
        reply: Reply<Known>,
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
    /// Android is started for this if it isn't running.
    Work(Work),
    Extras {
        reply: Reply<Vec<(Extra, &'static str)>>,
    },
    GoogleId {
        reply: Reply<String>,
    },
    /// Download Android for the first time.
    Download {
        version: Version,
        /// With Google's apps.
        google: bool,
        reply: Reply<()>,
    },
    /// Someone used the desktop's controls for what this app plays.
    Media {
        package: String,
        wish: Wish,
    },
    /// Android was downloaded by something else.
    Downloaded,
    /// How much of Android, or of another version of it, has arrived. It isn't "ours" if an earlier daemon or the
    /// computer itself has started the download.
    Progress {
        download: Download,
        is_ours: bool,
    },
    /// Android was replaced or downloaded, or not.
    Replaced(std::result::Result<(), String>),
    StartAndroid,
    /// Do now what otherwise happens after some time without an app.
    Rest {
        how: Rest,
        reply: Reply<()>,
    },
    Status {
        reply: Reply<Status>,
    },
    /// The settings that only this computer's administrator can change.
    Fixed {
        reply: Reply<Vec<String>>,
    },
    Desktop(Setting),
    Notification(Reaction),
    Android(android::Outcome),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Rest {
    Sleep,
    /// Sleep, and move the memory to swap.
    Hibernate,
    /// Stop Android, even if apps are open.
    Stop,
}

/// What needs Android, and can take minutes.
pub enum Work {
    /// Describe an app file, and maybe install it.
    File { file: File, install: bool, reply: Reply<DescribedFile> },
    /// Download and install the newest version, or remove it.
    Extra { extra: Extra, add: bool, reply: Reply<()> },
    /// Change which Waydroid Android comes from.
    Version { version: Version, reply: Reply<()> },
}

pub struct Status {
    /// Whether Android is "missing", "downloading", "stopped", "starting" or "running".
    pub android: &'static str,
    /// What went wrong if it should be running, or empty.
    pub problem: String,
    /// What is being downloaded or replaced, until the new Android runs. This is its name in `InstallProgress`, or empty.
    pub changing: &'static str,
}

/// An app file and its icon, which is a PNG image.
pub type DescribedFile = (AppFile, Vec<u8>);

pub struct AppInfo {
    pub app: App,
    pub is_open: bool,
    pub internet: bool,
    pub notifications: bool,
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

    /// Tells the panel that `Status`, `Settings`, `Apps` or `Extras` would now give another answer.
    pub fn announce(&self, signal: &str) {
        self.signal(signal, &());
    }

    pub fn install_progress(&self, name: &str, percent: u32) {
        self.signal("InstallProgress", &(name, percent));
    }

    pub fn download_progress(&self, download: Download) {
        self.signal("DownloadProgress", &(download.done, download.total, download.per_second));
    }

    fn signal(&self, name: &str, body: &(impl serde::Serialize + zvariant::DynamicType)) {
        if let Err(error) = self.connection.emit_signal(None::<&str>, PATH, NAME, name, body) {
            eprintln!("apklander: can't send {name}: {error}");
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

impl Service {
    async fn running(&self) -> fdo::Result<Vec<Running>> {
        Ok(packages::running(&self.ask(|reply| Command::Known { reply }).await?))
    }
}

type Dictionary = HashMap<&'static str, zvariant::Value<'static>>;

fn open_file(path: &str) -> fdo::Result<File> {
    let failed = |reason: String| fdo::Error::Failed(format!("Can't read {path}: {reason}"));
    // Opening anything else, such as a pipe, could wait forever.
    if !std::fs::metadata(path).map_err(|error| failed(error.to_string()))?.is_file() {
        return Err(failed("it isn't a file".into()));
    }
    File::open(path).map_err(|error| failed(error.to_string()))
}

fn extra(name: &str) -> fdo::Result<Extra> {
    Extra::from_name(name).ok_or_else(|| fdo::Error::InvalidArgs(format!("there is no {name:?}")))
}

fn version(name: &str) -> fdo::Result<Version> {
    Version::from_name(name).ok_or_else(|| {
        fdo::Error::InvalidArgs(format!("there is no {name:?}, only \"apklander\" and \"original\""))
    })
}

fn describe((file, icon): DescribedFile) -> Dictionary {
    let installed = match file.installed {
        Installed::No => "no",
        Installed::Older => "older",
        Installed::Same => "same",
        Installed::Newer => "newer",
    };
    HashMap::from([
        ("package", file.package.into()),
        ("name", file.name.into()),
        ("version", file.version.into()),
        ("arm", file.arm.into()),
        ("installed", installed.into()),
        ("icon", icon.into()),
    ])
}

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

    /// "android" is "stopped", "starting", "running", "missing" if it was never downloaded, or "downloading", also while
    /// it's being replaced with another one. "problem" is a text for people, or empty. "waydroid" says which Waydroid
    /// Android comes from, like in `Download`, and is empty if there is none. "changing" is what is being downloaded or
    /// replaced, until the new Android runs: the name that `InstallProgress` has for it, or empty. With "old_fixes",
    /// there is a newer release of APKLander's version of Waydroid, and `ChangeWaydroid` gets it.
    async fn status(&self) -> fdo::Result<Dictionary> {
        let Status { android, problem, changing } = self.ask(|reply| Command::Status { reply }).await?;
        let waydroid = waydroid::downloaded().map_or("", |downloaded| downloaded.version.name());
        Ok(HashMap::from([
            ("android", android.into()),
            ("problem", problem.into()),
            ("waydroid", waydroid.into()),
            ("changing", changing.into()),
            ("old_fixes", waydroid::has_old_fixes().into()),
        ]))
    }

    /// Starts Android if it isn't running, without opening an app. `StatusChanged` tells how that goes.
    async fn start_android(&self) {
        self.0.push(Command::StartAndroid);
    }

    /// Downloads Android if it's "missing", sets it up and starts it. "google" chooses the one with Google's own Play
    /// Store and services. "waydroid" is "apklander" for APKLander's version of Waydroid, which has some fixes, or
    /// "original". `InstallProgress` tells how that goes, with the name "android", and so does `DownloadProgress`.
    async fn download(&self, google: bool, waydroid: String) -> fdo::Result<()> {
        let version = version(&waydroid)?;
        self.ask(|reply| Command::Download { version, google, reply }).await
    }

    /// Changes to the other Waydroid, which is "apklander" or "original", or to the newest "apklander". That closes all apps and starts Android again.
    /// Apps and their data stay. `InstallProgress` has the name "waydroid" for this, and there is only any if the two
    /// have a different Android.
    async fn change_waydroid(&self, name: String) -> fdo::Result<()> {
        let version = version(&name)?;
        self.ask(|reply| Command::Work(Work::Version { version, reply })).await
    }

    /// Lets Android sleep now, until something needs it. Fails while an app is open.
    async fn sleep(&self) -> fdo::Result<()> {
        self.ask(|reply| Command::Rest { how: Rest::Sleep, reply }).await
    }

    /// Like `Sleep`, and moves Android's memory to swap.
    async fn hibernate(&self) -> fdo::Result<()> {
        self.ask(|reply| Command::Rest { how: Rest::Hibernate, reply }).await
    }

    /// Stops Android, and with it all open apps.
    async fn stop_android(&self) -> fdo::Result<()> {
        self.ask(|reply| Command::Rest { how: Rest::Stop, reply }).await
    }

    /// The installed apps that have an icon. "abi" is Android's name for the kind of processor an app is made for, like
    /// "x86_64" or "arm64-v8a". It's empty if the app runs on any.
    async fn apps(&self) -> fdo::Result<Vec<Dictionary>> {
        let apps = self.ask(|reply| Command::Apps { reply }).await?;
        Ok(apps
            .into_iter()
            .map(|AppInfo { app, is_open, internet, notifications }| {
                HashMap::from([
                    ("package", app.package.into()),
                    ("name", app.name.into()),
                    ("icon", app.icon.to_string_lossy().into_owned().into()),
                    ("system", app.system.into()),
                    ("abi", app.abi.into()),
                    ("shown", app.shown.into()),
                    ("open", is_open.into()),
                    ("internet", internet.into()),
                    ("notifications", notifications.into()),
                ])
            })
            .collect())
    }

    /// What is in an app file, without installing it: "package", "name", "version", "icon" (a PNG image), "arm"
    /// (only made for ARM) and "installed" ("no", or an "older", the "same" or a "newer" version).
    async fn describe_file(&self, path: String) -> fdo::Result<Dictionary> {
        let file = open_file(&path)?;
        self.ask(|reply| Command::Work(Work::File { file, install: false, reply })).await.map(describe)
    }

    /// Installs an app file, or updates the app. Answers like `DescribeFile` once that is done.
    async fn install(&self, path: String) -> fdo::Result<Dictionary> {
        let file = open_file(&path)?;
        self.ask(|reply| Command::Work(Work::File { file, install: true, reply })).await.map(describe)
    }

    /// What APKLander can download by itself, and whether each is "missing", "adding", "installed" or "removing". Without
    /// Android running, it can be "unknown" as well. "aurora-store" is an app store with the apps from Google Play,
    /// "microg" a free replacement for Google's services, and "google-play" a version of Android with Google's own apps.
    async fn extras(&self) -> fdo::Result<Dictionary> {
        let extras = self.ask(|reply| Command::Extras { reply }).await?;
        Ok(extras.into_iter().map(|(extra, state)| (extra.name(), state.into())).collect())
    }

    /// Downloads one of the `Extras` and installs it, or updates it.
    async fn add(&self, name: String) -> fdo::Result<()> {
        let extra = extra(&name)?;
        self.ask(|reply| Command::Work(Work::Extra { extra, add: true, reply })).await
    }

    /// Uninstalls one of the `Extras`, with everything it has saved.
    async fn remove(&self, name: String) -> fdo::Result<()> {
        let extra = extra(&name)?;
        self.ask(|reply| Command::Work(Work::Extra { extra, add: false, reply })).await
    }

    /// The number that Google knows this Android by. People have to register it before Google Play lets them sign in.
    /// Android only gets one some time after "google-play" was added, and this fails until then.
    async fn google_id(&self) -> fdo::Result<String> {
        self.ask(|reply| Command::GoogleId { reply }).await
    }

    /// What Android uses of the computer: "allowed" is the number of cores it may use, "used" the computing time in
    /// microseconds since it started, "memory" and "swap" are bytes, and "asleep" says that it's frozen. Empty if
    /// Android isn't running.
    async fn usage(&self) -> Dictionary {
        waydroid::measure().map_or_else(HashMap::new, |usage| {
            HashMap::from([
                ("allowed", (usage.allowed as u32).into()),
                ("used", usage.used.into()),
                ("asleep", usage.is_frozen.into()),
                ("memory", usage.memory.into()),
                ("swap", usage.swap.into()),
            ])
        })
    }

    /// The apps that are running, largest first. "memory" and "swap" are the bytes that ending the app would free, and
    /// "used" says that it's open or plays something. Leaves out what Android needs. Doesn't wake Android up.
    async fn running_apps(&self) -> fdo::Result<Vec<Dictionary>> {
        let describe = |app: Running| {
            HashMap::from([
                ("package", app.package.into()),
                ("name", app.name.into()),
                ("system", app.system.into()),
                ("used", app.in_use.into()),
                ("memory", app.memory.into()),
                ("swap", app.swap.into()),
            ])
        };
        Ok(self.running().await?.into_iter().map(describe).collect())
    }

    /// Ends the running apps that aren't "used" and didn't come with Android. Returns how many.
    async fn stop_unused(&self) -> fdo::Result<u32> {
        let mut count = 0;
        for app in self.running().await?.into_iter().filter(|app| !app.in_use && !app.system) {
            self.stop(app.package).await?;
            count += 1;
        }
        Ok(count)
    }

    /// Everything that can be turned off, also what has no icon. "group" is "unneeded" for parts of Android without a use
    /// on a computer, "optional" for those that some people use, "careful" for those that others may need, and "other"
    /// for all other apps. Only known once Android has run.
    async fn packages(&self) -> fdo::Result<Vec<Dictionary>> {
        let packages = self.ask(|reply| Command::Packages { reply }).await?;
        let describe = |(package, enabled): (Package, bool)| {
            Some(HashMap::from([
                ("group", package.group()?.name().into()),
                ("package", package.package.into()),
                ("name", package.name.into()),
                ("system", package.system.into()),
                ("enabled", enabled.into()),
            ]))
        };
        Ok(packages.into_iter().filter_map(describe).collect())
    }

    /// Turns apps off, so that they can't run, or on again. They keep their data. The same as setting
    /// "apps.org.example.chat.enabled" for each of them.
    async fn set_enabled(&self, packages: Vec<String>, enabled: bool) -> fdo::Result<()> {
        self.ask(|reply| Command::SetEnabled { packages, enabled, reply }).await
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

    #[zbus(signal)]
    async fn extras_changed(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    /// How much of an app's files Android has received. The name is the package, that of one of the `Extras`, "android"
    /// for the first download of Android itself, or "waydroid" for the one after `ChangeWaydroid`.
    #[zbus(signal)]
    async fn install_progress(emitter: &SignalEmitter<'_>, name: &str, percent: u32) -> zbus::Result<()>;

    /// How many bytes of Android have arrived, of how many, and how many arrive per second. This is for the first
    /// download and for replacing Android.
    #[zbus(signal)]
    async fn download_progress(
        emitter: &SignalEmitter<'_>,
        done: u64,
        total: u64,
        per_second: u64,
    ) -> zbus::Result<()>;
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

/// Asks the daemon to open an app.
pub fn open(package: &str) -> Result<()> {
    let token = std::env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
    ask("Open", &(package, token)).map(drop)
}

/// Asks the daemon to install an app file. Returns the app's name and version.
pub fn install(path: &str) -> Result<(String, String)> {
    let answer = ask("Install", &path)?;
    let app: HashMap<String, OwnedValue> = answer.body().deserialize()?;
    let text = |key| app.get(key).and_then(|value| value.downcast_ref::<String>().ok()).unwrap_or_default();
    Ok((text("name"), text("version")))
}

/// Asks the daemon to download and install one of the extras, or to remove it.
pub fn change_extra(name: &str, add: bool) -> Result<()> {
    let method = if add { "Add" } else { "Remove" };
    // Both replace Android with another version.
    if name == Extra::GooglePlay.name() {
        return with_progress(|| ask(method, &name).map(drop));
    }
    ask(method, &name).map(drop)
}

pub fn download(google: bool, version: Version) -> Result<()> {
    println!("Downloading Android…");
    with_progress(|| ask("Download", &(google, version.name())).map(drop))
}

/// Asks the daemon to change which Waydroid Android comes from.
pub fn change_version(version: Version) -> Result<()> {
    let name = describe_version(version);
    if waydroid::downloaded().is_some_and(|downloaded| downloaded.version == version) {
        if !waydroid::has_old_fixes() {
            println!("Android already comes from {name}");
            return Ok(());
        }
        println!("Updating {name}. Android starts again for that…");
    } else {
        println!("Changing to {name}. Android starts again for that…");
    }
    with_progress(|| ask("ChangeWaydroid", &version.name()).map(drop))
}

pub fn describe_version(version: Version) -> &'static str {
    match version {
        Version::Apklander => "APKLander's version of Waydroid",
        Version::Original => "the original Waydroid",
    }
}

/// Waits for something that downloads Android, and prints how much of it has arrived.
fn with_progress(wait: impl FnOnce() -> Result<()>) -> Result<()> {
    let messages = blocking::Connection::session()?;
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .path(PATH)?
        .interface(NAME)?
        .member("DownloadProgress")?
        .build();
    let progress = blocking::MessageIterator::for_match_rule(rule, &messages, None)?;
    std::thread::spawn(move || {
        for message in progress.flatten() {
            if let Ok((done, total, per_second)) = message.body().deserialize() {
                // This also clears what is left of a longer line.
                print!("\r{}\x1b[K", describe_download(Download { done, total, per_second }));
                let _ = std::io::stdout().flush();
            }
        }
    });
    let result = wait();
    println!();
    result
}

/// Says how a download goes. The panel does the same in `Daemon::downloadDetails`.
fn describe_download(download: Download) -> String {
    let Download { done, total, per_second } = download;
    if done >= total {
        return "Android is being set up…".into();
    }
    let size = |bytes: u64| match bytes {
        1_000_000_000.. => format!("{:.1} GB", bytes as f64 / 1e9),
        1_000_000.. => format!("{} MB", bytes / 1_000_000),
        _ => format!("{} kB", bytes / 1000),
    };
    let arrived = format!("{} of {}", size(done), size(total));
    if per_second == 0 {
        return format!("{arrived}, waiting for the server");
    }
    let speed = match per_second {
        1_000_000.. => format!("{:.1} MB/s", per_second as f64 / 1e6),
        _ => format!("{} kB/s", per_second / 1000),
    };
    let left = match ((total - done) / per_second).div_ceil(60) {
        0 | 1 => "about a minute left".into(),
        minutes @ ..=90 => format!("about {minutes} minutes left"),
        minutes => format!("about {} hours left", minutes.div_ceil(60)),
    };
    format!("{arrived}, {speed}, {left}")
}

/// Prints what each running app uses.
pub fn list_memory() -> Result<()> {
    let apps: Vec<HashMap<String, OwnedValue>> = ask("RunningApps", &())?.body().deserialize()?;
    let mut lines = Vec::new();
    let megabytes = |bytes: u64| format!("{} MB", bytes >> 20);
    if let Some(usage) = waydroid::measure() {
        lines.push(format!(
            "{:>8} {:>8}  Android with all apps",
            megabytes(usage.memory),
            megabytes(usage.swap)
        ));
    }
    lines.push(format!("{:>8} {:>8}", "memory", "in swap"));
    for app in apps {
        let text =
            |key| app.get(key).and_then(|value| value.downcast_ref::<String>().ok()).unwrap_or_default();
        let size = |key| {
            app.get(key).and_then(|value| value.downcast_ref::<u64>().ok()).map(megabytes).unwrap_or_default()
        };
        let used = app.get("used").is_some_and(|value| value.downcast_ref() == Ok(true));
        let mark = if used { ", in use" } else { "" };
        lines.push(format!(
            "{:>8} {:>8}  {} ({}{mark})",
            size("memory"),
            size("swap"),
            text("name"),
            text("package")
        ));
    }
    // Fails if nobody reads all of it, which is fine.
    let _ = writeln!(std::io::stdout(), "{}", lines.join("\n"));
    Ok(())
}

/// Ends an app, or all that nobody uses.
pub fn kill(package: Option<&str>) -> Result<()> {
    let Some(package) = package else {
        let count: u32 = ask("StopUnused", &())?.body().deserialize()?;
        println!("Ended {count} {}", if count == 1 { "app" } else { "apps" });
        return Ok(());
    };
    ask("Stop", &package).map(drop)
}

/// Prints the number that people have to register with Google.
pub fn google_id() -> Result<()> {
    println!("{}", ask("GoogleId", &())?.body().deserialize::<String>()?);
    Ok(())
}

/// Calls a method of the daemon. The desktop starts the daemon for this if it's installed.
fn ask(method: &str, arguments: &(impl serde::Serialize + zvariant::DynamicType)) -> Result<zbus::Message> {
    let result =
        blocking::Connection::session()?.call_method(Some(NAME), PATH, Some(NAME), method, arguments);
    match result {
        Ok(answer) => Ok(answer),
        Err(zbus::Error::MethodError(name, message, _)) => Err(match name.as_str() {
            NOT_RUNNING => "the daemon isn't running. Start it with: apklander daemon".into(),
            _ => message.unwrap_or_else(|| name.to_string()),
        }
        .into()),
        Err(error) => Err(error.into()),
    }
}

/// Calls a method of the daemon, but doesn't start it for that. `None` means that it isn't running.
fn ask_if_running<T>(method: &str) -> Result<Option<T>>
where
    T: for<'a> zvariant::DynamicDeserialize<'a>,
{
    let daemon = blocking::Proxy::new(&blocking::Connection::session()?, NAME, PATH, NAME)?;
    match daemon.call_with_flags::<_, _, T>(method, MethodFlags::NoAutoStart.into(), &()) {
        Err(zbus::Error::MethodError(name, message, _)) => match name.as_str() {
            NOT_RUNNING | NOT_STARTED => Ok(None),
            _ => Err(message.unwrap_or_else(|| name.to_string()).into()),
        },
        answer => Ok(Some(answer?.ok_or("the daemon didn't answer")?)),
    }
}

/// Has Android sleep, hibernate or stop now.
pub fn rest(how: Rest) -> Result<()> {
    let method = match how {
        Rest::Sleep => "Sleep",
        Rest::Hibernate => "Hibernate",
        Rest::Stop => "StopAndroid",
    };
    ask_if_running(method)?.ok_or_else(|| "the daemon isn't running".into())
}

/// What the daemon says about Android, and about a problem with it. Doesn't start the daemon.
pub fn status() -> Result<(String, String)> {
    let Some(status) = ask_if_running::<HashMap<String, OwnedValue>>("Status")? else {
        return Ok(("stopped".into(), "the daemon isn't running".into()));
    };
    let text =
        |key| status.get(key).and_then(|value| value.downcast_ref::<String>().ok()).unwrap_or_default();
    Ok((text("android"), text("problem")))
}

/// Shows an error on the desktop, for apps started from a menu.
pub fn notify_error(package: &str, error: &dyn std::fmt::Display) {
    notify("dialog-error", &format!("Can't open {package}"), &error.to_string(), None);
}

/// Without a duration, the desktop decides how long people can see it.
pub fn notify(icon: &str, title: &str, text: &str, duration: Option<Duration>) {
    let name = "org.freedesktop.Notifications";
    // Some desktops show the text as HTML.
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    let (actions, hints) = ([""; 0], HashMap::<&str, zvariant::Value>::new());
    let duration = duration.map_or(-1, |duration| duration.as_millis() as i32);
    let message = ("APKLander", 0u32, icon, title, text, actions.as_slice(), hints, duration);
    // The error is printed as well, so nothing is lost without a notification service.
    let _ = blocking::Connection::session().and_then(|session| {
        session.call_method(Some(name), "/org/freedesktop/Notifications", Some(name), "Notify", &message)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_downloads() {
        let text = |done, total, per_second| describe_download(Download { done, total, per_second });
        let total = 1_381_000_000;
        assert_eq!(text(200_000_000, total, 640_000), "200 MB of 1.4 GB, 640 kB/s, about 31 minutes left");
        assert_eq!(text(1_100_000_000, total, 5_200_000), "1.1 GB of 1.4 GB, 5.2 MB/s, about a minute left");
        assert_eq!(text(0, total, 100_000), "0 kB of 1.4 GB, 100 kB/s, about 4 hours left");
        assert_eq!(text(500_000, total, 0), "500 kB of 1.4 GB, waiting for the server");
        assert_eq!(text(total, total, 0), "Android is being set up…");
    }
}
