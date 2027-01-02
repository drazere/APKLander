// SPDX-License-Identifier: GPL-3.0-or-later
//! Looks for what keeps apps from working on this computer. Only reads, and starts nothing.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use crate::{
    Result,
    android::NOT_DOWNLOADED,
    config::Config,
    dbus,
    waydroid::{self, Downloaded, State, Version},
    wayland::Wayland,
};

/// The oldest Waydroid this is tested with.
const WAYDROID: (u32, u32) = (1, 6);

/// With less than this, Android soon can't save anything.
const LITTLE_SPACE: u64 = 1_000_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Level {
    Fine,
    /// Something doesn't work, but most apps do.
    Note,
    Problem,
}

type Finding = (Level, String);

fn fine(text: impl Into<String>) -> Finding {
    (Level::Fine, text.into())
}

fn note(text: impl Into<String>) -> Finding {
    (Level::Note, text.into())
}

fn problem(text: impl Into<String>) -> Finding {
    (Level::Problem, text.into())
}

/// Prints everything it finds. Fails if apps can't work like this.
pub fn run() -> Result<()> {
    let mut problems = 0;
    let mut show = |name: &str, (level, text): Finding| {
        let mark = match level {
            Level::Fine => "ok",
            Level::Note => "note",
            Level::Problem => "PROBLEM",
        };
        println!("{mark:<8} {name:<9} {text}");
        problems += usize::from(level == Level::Problem);
    };
    show("Desktop", desktop());
    show("Graphics", graphics(&gpu_drivers()));
    show("Sound", sound());
    show("Linux", linux());
    let waydroid = version();
    let is_installed = waydroid.0 != Level::Problem;
    show("Waydroid", waydroid);
    if is_installed {
        show("Android", android());
    }
    if is_installed && waydroid::is_downloaded() {
        show("ARM apps", arm());
        show("Disk", disk());
        show("Internet", internet());
    }
    show("Settings", settings());
    match problems {
        0 => Ok(()),
        1 => Err("found a problem".into()),
        count => Err(format!("found {count} problems").into()),
    }
}

fn desktop() -> Finding {
    match Wayland::check() {
        Ok(()) => fine("It can show the windows of apps"),
        Err(error) => problem(error.to_string()),
    }
}

/// The names of the drivers for all graphics cards that can draw.
fn gpu_drivers() -> Vec<String> {
    let cards = fs::read_dir("/sys/class/drm").into_iter().flatten().flatten();
    let cards = cards.filter(|card| card.file_name().to_string_lossy().starts_with("renderD"));
    let driver = |card: PathBuf| fs::read_link(card.join("device/driver")).ok();
    let mut drivers: Vec<String> = cards
        .filter_map(|card| Some(driver(card.path())?.file_name()?.to_string_lossy().into_owned()))
        .collect();
    drivers.sort();
    drivers
}

fn graphics(drivers: &[String]) -> Finding {
    let (nvidia, others): (Vec<&str>, Vec<&str>) =
        drivers.iter().map(String::as_str).partition(|driver| *driver == "nvidia");
    match (nvidia.is_empty(), others.as_slice()) {
        (true, []) => problem("There is no graphics card that Android can draw with"),
        (false, []) => problem("NVIDIA's own driver doesn't work in Waydroid. The free driver, nouveau, may"),
        (true, others) => fine(format!("Android can draw with {}", others.join(", "))),
        (false, others) => note(format!(
            "Android draws with {}, because NVIDIA's own driver doesn't work in Waydroid. If windows stay empty, \
             have the desktop use the same graphics card",
            others.join(", ")
        )),
    }
}

fn sound() -> Finding {
    match waydroid::has_sound() {
        true => fine("A sound service is running"),
        false => problem(waydroid::NO_SOUND),
    }
}

fn linux() -> Finding {
    if waydroid::is_kernel_replaced() {
        return problem(waydroid::KERNEL_REPLACED);
    }
    let read = |path: &Path| fs::read_to_string(path).unwrap_or_default();
    // Debian's kernel only has the driver, without the file system. Waydroid gives its device another name then.
    let is_loaded = ["/dev/binder", "/sys/module/binder_linux"].iter().any(|path| Path::new(path).exists())
        || has_binder(&read(Path::new("/proc/filesystems")));
    if is_loaded {
        return fine("The kernel has binder, which Android needs");
    }
    let release = read(Path::new("/proc/sys/kernel/osrelease"));
    let folders = ["/run/booted-system/kernel-modules/lib/modules", "/usr/lib/modules", "/lib/modules"];
    let drivers = folders.iter().map(|folder| Path::new(folder).join(release.trim()));
    let Some(drivers) = drivers.into_iter().find(|folder| folder.exists()) else {
        return note("Can't tell whether the kernel has binder, which Android needs");
    };
    if ["modules.dep", "modules.builtin"].iter().any(|list| has_binder(&read(&drivers.join(list)))) {
        fine("The kernel has binder, which Android needs. It isn't loaded yet")
    } else {
        problem("This kernel doesn't have binder, which Android needs. Install a kernel that does")
    }
}

/// Whether a list from the kernel has the file system or the driver for Android's messages.
fn has_binder(list: &str) -> bool {
    let words = list.split(|c: char| c.is_whitespace() || c == '/' || c == ':');
    words
        .map(|word| word.split('.').next().unwrap_or(word))
        .any(|word| ["binder", "binder_linux", "rust_binder"].contains(&word))
}

fn version() -> Finding {
    let output = match Command::new("waydroid").arg("--version").output() {
        Ok(output) => output,
        Err(error) => return problem(format!("Can't run waydroid: {error}. Is it installed?")),
    };
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    match numbers(&version) {
        Some(numbers) if numbers < WAYDROID => note(format!(
            "Version {version} is older than {}.{}, so some things may not work",
            WAYDROID.0, WAYDROID.1
        )),
        Some(_) if waydroid::has_old_fixes() => note(format!(
            "Version {version}. There is a newer release of APKLander's fixes: apklander waydroid apklander"
        )),
        Some(_) => fine(match waydroid::downloaded() {
            Some(Downloaded { version: Version::Apklander, .. }) => {
                format!("Version {version}, with APKLander's fixes for Android")
            }
            _ => format!("Version {version}"),
        }),
        None => note("It doesn't say which version it is"),
    }
}

fn numbers(version: &str) -> Option<(u32, u32)> {
    let mut parts = version.split('.');
    Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
}

fn android() -> Finding {
    if !waydroid::is_downloaded() {
        return problem(NOT_DOWNLOADED);
    }
    if !waydroid::bridge_is_installed() {
        return note("APKLander's part isn't in it yet. That happens when the first app opens");
    }
    match waydroid::state(false) {
        Ok(State::Running) => fine("It's running"),
        Ok(State::Frozen) => fine("It's asleep"),
        Ok(State::Busy) => fine("It's starting or stopping"),
        // Waydroid's service starts together with Android.
        Ok(State::Stopped | State::Unreachable(_)) => fine("It's stopped, and starts when an app opens"),
        Ok(State::NotDownloaded) => problem(NOT_DOWNLOADED),
        Err(error) => problem(error.to_string()),
    }
}

fn arm() -> Finding {
    if cfg!(target_arch = "aarch64") {
        return fine("This computer runs them by itself");
    }
    match waydroid::arm_translator() {
        Some(name) => fine(format!("They run through {name}")),
        None => note(
            "Apps that are only made for ARM can't run. To change that: sudo apklander-setup install --arm-translator download",
        ),
    }
}

fn disk() -> Finding {
    match waydroid::free_space() {
        Ok(free) if free < LITTLE_SPACE => {
            problem(format!("Only {} MB are free for Android and its apps", free / 1_000_000))
        }
        Ok(free) => fine(format!("{} GB are free for Android and its apps", free / 1_000_000_000)),
        Err(error) => note(format!("Can't tell how much space is free: {error}")),
    }
}

/// The daemon knows this from Android, so only while that runs.
fn internet() -> Finding {
    match dbus::status() {
        Ok((android, text)) if android == "running" && text.is_empty() => fine("Android is connected"),
        Ok((android, text)) if android == "running" => {
            problem(format!("{text}. See \"Troubleshooting\" at the end of APKLander's README"))
        }
        Ok(_) => note("Can't tell while Android isn't running. Open an app and try again"),
        Err(error) => problem(format!("APKLander's service doesn't answer: {error}")),
    }
}

fn settings() -> Finding {
    match Config::load().map(|config| config.problems()) {
        Ok(problems) if problems.is_empty() => fine("They can be read"),
        Ok(problems) => note(problems.join(". ")),
        Err(error) => problem(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_binder() {
        assert!(has_binder("nodev\tsysfs\nnodev\tbinder\n\text4\n"));
        assert!(has_binder("kernel/drivers/android/binder_linux.ko.zst:\n"));
        assert!(has_binder("kernel/drivers/android/binder/rust_binder.ko\n"));
        assert!(!has_binder("nodev\tsysfs\n\text4\nkernel/drivers/bookbinder.ko:\n"));
        assert!(!has_binder(""));
    }

    #[test]
    fn judges_graphics_cards() {
        let level =
            |drivers: &[&str]| graphics(&drivers.iter().map(|name| name.to_string()).collect::<Vec<_>>()).0;
        assert_eq!(level(&["i915"]), Level::Fine);
        assert_eq!(level(&["amdgpu", "nvidia"]), Level::Note);
        assert_eq!(level(&["nvidia"]), Level::Problem);
        assert_eq!(level(&[]), Level::Problem);
    }

    #[test]
    fn compares_versions() {
        assert_eq!(numbers("1.6.3"), Some((1, 6)));
        assert!(numbers("1.10.0") > Some(WAYDROID) && numbers("1.5.4") < Some(WAYDROID));
        assert_eq!(numbers(""), None);
    }
}
