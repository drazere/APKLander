// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything that is installed in Android, also what has no icon: which of it can be turned off, and how much memory it
//! uses.

use std::{collections::HashMap, fs, path::Path, sync::Arc};

use crate::{
    launcher::{clean_name, is_package_name},
    waydroid,
};

#[derive(Debug, Clone, PartialEq)]
pub struct Package {
    pub package: String,
    pub name: String,
    /// The Linux user that it runs as. Some packages share one.
    pub uid: u32,
    /// Came with Android.
    pub system: bool,
    /// Can be opened, or could be if it wasn't turned off.
    pub has_screen: bool,
}

/// How much people miss when a package is turned off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    /// Has no use on a computer.
    Unneeded,
    /// Some people use it.
    Optional,
    /// Does something for others now and then.
    Careful,
    /// An app that the user knows better than we do.
    Other,
}

impl Group {
    pub fn name(self) -> &'static str {
        match self {
            Self::Unneeded => "unneeded",
            Self::Optional => "optional",
            Self::Careful => "careful",
            Self::Other => "other",
        }
    }
}

/// These were all turned off together in a test, and Android and other apps still worked.
const KNOWN: &[(Group, &[&str])] = &[
    (
        Group::Unneeded,
        &[
            "com.android.adservices.api",
            "com.android.bips",
            "com.android.dreams.basic",
            "com.android.dreams.phototable",
            "com.android.dynsystem",
            "com.android.egg",
            "com.android.emergency",
            "com.android.hotspot2.osulogin",
            "com.android.nfc",
            "com.android.ondevicepersonalization.services",
            "com.android.printspooler",
            "com.android.simappdialog",
            "com.android.wallpaper",
            "com.android.wallpaper.livepicker",
            "com.google.android.apps.googlecamera.fishfood",
            "com.google.android.apps.restore",
            "com.google.android.feedback",
            "com.google.android.gms.location.history",
            "com.google.android.gms.supervision",
            "com.google.android.googlequicksearchbox",
            "com.google.android.printservice.recommendation",
            "com.google.android.projection.gearhead",
            "com.stevesoltys.seedvault",
            "org.calyxos.backup.contacts",
            "org.lineageos.backgrounds",
            "org.lineageos.profiles",
            "org.lineageos.waydroidupdater",
        ],
    ),
    (
        Group::Optional,
        &[
            "com.android.deskclock",
            "com.google.android.apps.messaging",
            "com.google.android.contacts",
            "com.google.android.ims",
            "com.google.android.syncadapters.calendar",
            "com.google.android.tts",
            "org.lineageos.aperture",
            "org.lineageos.eleven",
            "org.lineageos.etar",
            "org.lineageos.recorder",
        ],
    ),
    (
        Group::Careful,
        &[
            "com.android.managedprovisioning",
            "com.google.android.configupdater",
            "com.google.android.onetimeinitializer",
            "com.google.android.partnersetup",
            "com.google.android.setupwizard",
        ],
    ),
];

/// Google's versions of parts that Android needs, and the only app that lets people choose files for others.
const NEEDED: &[&str] = &[
    "com.android.documentsui",
    "com.google.android.documentsui",
    "com.google.android.ext.services",
    "com.google.android.ext.shared",
    "com.google.android.modulemetadata",
    "com.google.android.networkstack",
    "com.google.android.packageinstaller",
    "com.google.android.permissioncontroller",
    "com.google.android.providers.media.module",
    "com.google.android.webview",
];

/// Android's own parts have lower user IDs.
const FIRST_APP: u32 = 10_000;
/// Each of Android's users has so many user IDs. The last ones of them are for parts of apps that are locked in.
const PER_USER: u32 = 100_000;

impl Package {
    /// `None` if Android or APKLander needs it, or if nobody knows.
    pub fn group(&self) -> Option<Group> {
        let known = KNOWN.iter().find(|(_, packages)| packages.contains(&&*self.package));
        if let Some((group, _)) = known.filter(|_| self.system) {
            return Some(*group);
        }
        let is_needed = self.uid % PER_USER < FIRST_APP || NEEDED.contains(&&*self.package);
        let is_app = !self.system || self.has_screen || self.package.starts_with("com.google.");
        (is_app && !is_needed).then_some(Group::Other)
    }
}

/// Reads the bridge's list, with a line for each package. What it says comes from the apps, so it isn't trusted.
pub fn parse(list: &str) -> Vec<Package> {
    let line = |line: &str| {
        let mut fields = line.splitn(4, '\t');
        let mut next = || fields.next();
        let (uid, flags) = (next()?.parse().ok()?, next()?.parse::<u32>().ok()?);
        let package = next().filter(|package| is_package_name(package))?;
        let name = clean_name(next()?, package);
        Some(Package {
            package: package.into(),
            name,
            uid,
            system: flags & 1 != 0,
            has_screen: flags & 2 != 0,
        })
    };
    list.lines().filter_map(line).collect()
}

/// What the daemon knows about apps, for finding out what each of them uses.
#[derive(Clone)]
pub struct Known {
    pub packages: Arc<Vec<Package>>,
    /// Those that people see or hear.
    pub in_use: Vec<String>,
}

/// An app that is running, and what ending it would free, in bytes. Files that Linux could forget anyway don't count.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub package: String,
    pub name: String,
    pub system: bool,
    pub in_use: bool,
    pub memory: u64,
    pub swap: u64,
    pub uid: u32,
    pub has_screen: bool,
    /// How long its processes have worked, in hundredths of a second.
    pub cpu: u64,
}

struct Process {
    name: String,
    cpu: u64,
    uid: u32,
    memory: u64,
    swap: u64,
}

/// The running apps, largest first. The parts that Android needs are left out. Doesn't wake Android up.
pub fn running(known: &Known) -> Vec<Running> {
    // Some may have ended by now.
    let read_process = |id: String| {
        let read =
            |file| Some(String::from_utf8_lossy(&fs::read(format!("/proc/{id}/{file}")).ok()?).into_owned());
        process(&read("status")?, &read("cmdline")?, &read("stat")?)
    };
    let processes: Vec<_> = process_ids().into_iter().filter_map(read_process).collect();
    sum(&processes, known)
}

/// The numbers of all processes in Android.
pub fn process_ids() -> Vec<String> {
    let mut ids = Vec::new();
    collect(Path::new(waydroid::GROUP), &mut ids);
    ids
}

/// Android puts its processes into groups of their own, one inside the other.
fn collect(group: &Path, ids: &mut Vec<String>) {
    let list = fs::read_to_string(group.join("cgroup.procs")).unwrap_or_default();
    ids.extend(list.lines().map(String::from));
    for entry in fs::read_dir(group).into_iter().flatten().flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            collect(&entry.path(), ids);
        }
    }
}

/// Whether this user in Android is an app, and not Android itself.
pub fn is_app(uid: u32) -> bool {
    (FIRST_APP..FIRST_APP * 2).contains(&uid)
}

/// The user in Android that a process belongs to.
pub fn user_of(id: &str) -> Option<u32> {
    Some(status_field(&fs::read_to_string(format!("/proc/{id}/status")).ok()?, "Uid")? as u32)
}

fn status_field(status: &str, name: &str) -> Option<u64> {
    let line = status.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?;
    line.split_whitespace().next()?.parse().ok()
}

fn process(status: &str, command: &str, stat: &str) -> Option<Process> {
    let field = |name| status_field(status, name);
    // The name comes before this, and can have spaces.
    let numbers = stat.rsplit_once(") ")?.1.split(' ').skip(11).take(2);
    Some(Process {
        cpu: numbers.filter_map(|number| number.parse::<u64>().ok()).sum(),
        name: command.split('\0').next()?.into(),
        uid: field("Uid")? as u32,
        memory: field("RssAnon")? * 1024,
        swap: field("VmSwap")? * 1024,
    })
}

fn sum(processes: &[Process], known: &Known) -> Vec<Running> {
    // Every app starts as a copy of this process and shares what it hasn't changed. It would be counted for each of them.
    let zygotes = processes.iter().filter(|process| matches!(&*process.name, "zygote" | "zygote64"));
    let shared = zygotes.map(|zygote| zygote.memory + zygote.swap).min().unwrap_or(0);
    let mut apps = HashMap::<&str, Running>::new();
    for process in processes {
        let Some(package) = package(process, &known.packages).filter(|package| package.group().is_some())
        else {
            continue;
        };
        let app = apps.entry(&package.package).or_insert_with(|| Running {
            package: package.package.clone(),
            name: package.name.clone(),
            system: package.system,
            in_use: known.in_use.contains(&package.package),
            memory: 0,
            swap: 0,
            uid: package.uid,
            has_screen: package.has_screen,
            cpu: 0,
        });
        app.cpu += process.cpu;
        let all = process.memory + process.swap;
        let own = all.saturating_sub(shared);
        let swap = (own as f64 * process.swap as f64 / all.max(1) as f64) as u64;
        app.memory += own - swap;
        app.swap += swap;
    }
    let mut apps: Vec<_> = apps.into_values().collect();
    apps.sort_by(|a, b| {
        (b.memory + b.swap).cmp(&(a.memory + a.swap)).then_with(|| a.package.cmp(&b.package))
    });
    apps
}

/// Which app a process belongs to. Most are called like it, and maybe have a name of their own after a colon.
fn package<'a>(process: &Process, packages: &'a [Package]) -> Option<&'a Package> {
    if process.uid % PER_USER < FIRST_APP {
        return None;
    }
    let name = process.name.split(':').next()?;
    let of_user = || packages.iter().filter(|package| package.uid == process.uid);
    packages
        .iter()
        .find(|package| package.package == name)
        .or_else(|| of_user().find(|package| name.starts_with(&package.package)))
        .or_else(|| of_user().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(name: &str, uid: u32, system: bool, has_screen: bool) -> Package {
        Package { package: name.into(), name: name.into(), uid, system, has_screen }
    }

    #[test]
    fn protects_what_android_needs() {
        let group = |name, uid, system, has_screen| package(name, uid, system, has_screen).group();
        assert_eq!(
            group("com.google.android.projection.gearhead", 10_050, true, false),
            Some(Group::Unneeded)
        );
        assert_eq!(group("com.android.nfc", 1027, true, false), Some(Group::Unneeded));
        assert_eq!(group("com.android.systemui", 10_060, true, false), None);
        assert_eq!(group("com.android.settings", 1000, true, true), None);
        assert_eq!(group("com.android.documentsui", 10_061, true, true), None);
        assert_eq!(group("com.google.android.webview", 10_062, true, false), None);
        assert_eq!(group("io.github.drazere.apklander.keyboard", 10_063, true, false), None);
        assert_eq!(group("com.android.calculator2", 10_064, true, true), Some(Group::Other));
        assert_eq!(group("org.example.chat", 10_065, false, false), Some(Group::Other));
        // Only the one that came with Android is known.
        assert_eq!(group("com.android.egg", 10_066, false, true), Some(Group::Other));
    }

    #[test]
    fn reads_the_list_of_packages() {
        let list = "10065\t2\torg.example.chat\tChat\tand more\n1000\t3\tcom.android.settings\t\n\
                    x\t1\ta.b\tA\n10066\t1\t../x\tX\n10067\n";
        let packages = parse(list);
        assert_eq!(packages.len(), 2, "{packages:?}");
        assert_eq!(
            packages[0],
            Package { name: "Chatand more".into(), ..package("org.example.chat", 10_065, false, true) }
        );
        assert_eq!((packages[1].system, &*packages[1].name), (true, "com.android.settings"));
    }

    #[test]
    fn reads_a_process() {
        let status =
            "Name:\tx\nUid:\t10075\t10075\t10075\t10075\nRssAnon:\t    2048 kB\nVmSwap:\t       4 kB\n";
        let stat = "12 (a) b) S 1 1 0 0 -1 0 1 2 3 4 70 5 0 0 20";
        let found = process(status, "org.example.chat:push\0\0", stat).unwrap();
        assert_eq!(found.cpu, 75);
        assert_eq!((&*found.name, found.uid), ("org.example.chat:push", 10_075));
        assert_eq!((found.memory, found.swap), (2 << 20, 4 << 10));
        // Linux's own threads have no memory.
        assert!(process("Name:\tx\nUid:\t0\t0\t0\t0\n", "", stat).is_none());
    }

    #[test]
    fn adds_up_the_processes_of_an_app() {
        let process =
            |name: &str, uid, memory, swap| Process { name: name.into(), cpu: 1, uid, memory, swap };
        let processes = [
            process("zygote64", 0, 50, 0),
            process("zygote", 0, 30, 10),
            process("com.android.systemui", 10_060, 500, 0),
            process("system_server", 1000, 900, 0),
            process("org.example.chat", 10_065, 140, 0),
            process("org.example.chat:push", 10_065, 0, 90),
            process("com.google.process.gapps", 10_070, 60, 0),
            process("org.example.web:sandboxed_process0", 99_001, 100, 0),
            // Hasn't changed anything yet.
            process("org.example.new", 10_080, 20, 0),
        ];
        let packages = vec![
            package("com.android.systemui", 10_060, true, false),
            package("com.google.android.gms", 10_070, true, false),
            package("org.example.chat", 10_065, false, true),
            package("org.example.web", 10_066, false, true),
            package("org.example.new", 10_080, false, true),
        ];
        let known = Known { packages: packages.into(), in_use: vec!["org.example.web".into()] };
        let apps = sum(&processes, &known);
        let short: Vec<_> =
            apps.iter().map(|app| (&*app.package, app.memory, app.swap, app.in_use)).collect();
        assert_eq!(
            short,
            [
                ("org.example.chat", 100, 50, false),
                ("org.example.web", 60, 0, true),
                ("com.google.android.gms", 20, 0, false),
                ("org.example.new", 0, 0, false),
            ]
        );
    }
}
