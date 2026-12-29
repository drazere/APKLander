// SPDX-License-Identifier: GPL-3.0-or-later
//! Takes memory back from Android while it's awake. The daemon decides what nobody needs right now, and a service that
//! runs as root does the work, because Linux only lets root touch the memory of others.

use std::{
    collections::{HashMap, HashSet},
    fs, io,
    os::fd::AsRawFd,
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, PidfdFlags, pidfd_open};

use crate::{
    Result,
    packages::{self, Running},
    waydroid::GROUP,
};

/// How often to look at what the apps do.
const CHECK_INTERVAL: Duration = Duration::from_secs(60);
/// How long nobody may have needed an app before its memory is touched, and how long to wait between two times.
const PATIENCE: Duration = Duration::from_secs(5 * 60);
/// An app that works more than this is needed for something, like a download. In hundredths of a second for each second.
const BUSY: f64 = 1.0;
/// Moving less than this isn't worth it, in bytes.
const MIN_MEMORY: u64 = 8 << 20;
/// The name of a service can't be much longer than that.
const MAX_USERS: usize = 35;

/// How much is done. Each level includes the ones before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Off,
    /// Forgets files that weren't used for some time. Linux reads them again when they are needed.
    Light,
    /// Moves the memory of closed apps to swap.
    Moderate,
    /// Ends closed apps, and moves the unused parts of Android to swap.
    Heavy,
}

impl Level {
    pub fn new(name: &str) -> Self {
        match name {
            "light" => Self::Light,
            "moderate" => Self::Moderate,
            "heavy" => Self::Heavy,
            _ => Self::Off,
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// Apps to end.
    pub end: Vec<String>,
    /// The users in Android whose memory moves to swap. Each app is a user of its own.
    pub swap: Vec<u32>,
}

/// What is known about a running app since the last look.
struct Seen {
    cpu: u64,
    unused_since: Option<Instant>,
}

#[derive(Default)]
pub struct Shrinker {
    apps: HashMap<String, Seen>,
    looked: Option<Instant>,
    shrunk: Option<Instant>,
}

impl Shrinker {
    /// How long to wait until `next` has something to do.
    pub fn wait(&self, now: Instant) -> Duration {
        self.looked.map_or(Duration::ZERO, |looked| CHECK_INTERVAL.saturating_sub(now - looked))
    }

    /// Returns what has to happen now, if it's time for that.
    pub fn next(&mut self, level: Level, running: &[Running], now: Instant) -> Option<Plan> {
        let passed = self.looked.replace(now).map_or(0.0, |looked| (now - looked).as_secs_f64());
        let mut before = std::mem::take(&mut self.apps);
        for app in running {
            let old = before.remove(&app.package);
            let is_busy =
                old.as_ref().is_none_or(|old| app.cpu.saturating_sub(old.cpu) as f64 > BUSY * passed);
            let since = old.and_then(|old| old.unused_since).unwrap_or(now);
            let unused_since = (!app.in_use && !is_busy).then_some(since);
            self.apps.insert(app.package.clone(), Seen { cpu: app.cpu, unused_since });
        }
        if now - *self.shrunk.get_or_insert(now) < PATIENCE {
            return None;
        }
        self.shrunk = Some(now);

        let is_unused = |app: &&Running| {
            self.apps[&app.package].unused_since.is_some_and(|since| now - since >= PATIENCE)
        };
        let (unused, needed): (Vec<_>, Vec<_>) = running.iter().partition(is_unused);
        let (end, rest): (Vec<_>, Vec<_>) =
            unused.into_iter().partition(|app| level >= Level::Heavy && !app.system);
        // Some parts of Android share a user.
        let mut users: HashSet<u32> = needed.iter().map(|app| app.uid).collect();
        let is_closed_app = |app: &&&Running| level >= Level::Heavy || app.has_screen || !app.system;
        let swap = rest
            .iter()
            .filter(|_| level >= Level::Moderate)
            .filter(is_closed_app)
            .filter(|app| app.memory >= MIN_MEMORY && users.insert(app.uid))
            .map(|app| app.uid)
            .take(MAX_USERS)
            .collect();
        Some(Plan { end: end.into_iter().map(|app| app.package.clone()).collect(), swap })
    }
}

/// What the service gets as its name: the users, or "files" if there are none.
pub fn instance(users: &[u32]) -> String {
    if users.is_empty() {
        return "files".into();
    }
    users.iter().map(u32::to_string).collect::<Vec<_>>().join("-")
}

/// The other way round. Only takes users that belong to apps, because anyone at this computer can start the service.
fn users(instance: &str) -> Result<Vec<u32>> {
    if instance == "files" {
        return Ok(Vec::new());
    }
    let user = |text: &str| text.parse().ok().filter(|user| packages::is_app(*user));
    instance.split('-').map(user).collect::<Option<_>>().ok_or_else(|| "these aren't apps".into())
}

/// The part that runs as root.
pub fn run(instance: &str) -> Result<()> {
    let users = users(instance)?;
    if !users.is_empty() {
        page_out(&users);
    }
    forget_files().map_err(|error| format!("can't take memory back from Android: {error}"))?;
    Ok(())
}

/// Goes on for as long as nothing has to be read again.
fn forget_files() -> io::Result<()> {
    const PART: u64 = 64 << 20;
    /// Android needs some files at hand all the time.
    const KEEP: u64 = 400 << 20;
    let number = |name: &str| -> io::Result<u64> {
        let text = fs::read_to_string(format!("{GROUP}/memory.stat"))?;
        let line = text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(' ')?.parse().ok());
        Ok(line.unwrap_or(0))
    };
    for _ in 0..8 {
        // Linux picks those first that weren't used for the longest time. Its own count of them is often out of date.
        if number("file")?.saturating_sub(number("shmem")?) < KEEP {
            break;
        }
        let read_again = number("workingset_refault_file")?;
        match fs::write(format!("{GROUP}/memory.reclaim"), format!("{PART} swappiness=0")) {
            Ok(()) => {}
            // There is nothing left to forget, or this Linux is older than 6.9 and would use swap for it.
            Err(error) if matches!(error.raw_os_error(), Some(libc::EAGAIN | libc::EINVAL)) => break,
            Err(error) => return Err(error),
        }
        thread::sleep(Duration::from_secs(1));
        let pages = number("workingset_refault_file")?.saturating_sub(read_again);
        if pages * rustix::param::page_size() as u64 > PART / 8 {
            break;
        }
    }
    Ok(())
}

fn page_out(users: &[u32]) {
    for id in packages::process_ids() {
        // Other programs need swap too, so they get to keep a quarter of it.
        if !has_free_swap() {
            return;
        }
        let Some(process) = id.parse().ok().and_then(Pid::from_raw) else { continue };
        // From here on, the number can't come to mean another process.
        let Ok(handle) = pidfd_open(process, PidfdFlags::empty()) else { continue };
        if packages::user_of(&id).is_none_or(|user| !users.contains(&user)) {
            continue;
        }
        let maps = fs::read_to_string(format!("/proc/{id}/maps")).unwrap_or_default();
        for (start, length) in maps.lines().filter_map(own_memory) {
            let part = libc::iovec { iov_base: start as *mut _, iov_len: length };
            // SAFETY: Linux only reads `part`, which lives until the call returns. Its address belongs to the other
            // process and is never used in this one. The advice doesn't change what is in that memory.
            unsafe {
                // Some parts can't move, and some are gone by now. That's fine.
                libc::syscall(
                    libc::SYS_process_madvise,
                    handle.as_raw_fd(),
                    &raw const part,
                    1usize,
                    libc::MADV_PAGEOUT,
                    0u32,
                );
            }
        }
    }
}

/// The start and length of memory that a process has for itself, from a line of its list.
fn own_memory(line: &str) -> Option<(usize, usize)> {
    let mut fields = line.split_whitespace();
    let (start, end) = fields.next()?.split_once('-')?;
    if fields.next()? != "rw-p" {
        return None;
    }
    let start = usize::from_str_radix(start, 16).ok()?;
    let length = usize::from_str_radix(end, 16).ok()?.checked_sub(start)?;
    Some((start, length))
}

fn has_free_swap() -> bool {
    let text = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let number = |name| {
        let line = text.lines().find_map(|line| line.strip_prefix(name))?;
        line.split_whitespace().next()?.parse::<u64>().ok()
    };
    let (all, free) = (number("SwapTotal:").unwrap_or(0), number("SwapFree:").unwrap_or(0));
    all > 0 && free >= all / 4
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    fn app(name: &str, uid: u32, system: bool, has_screen: bool) -> Running {
        Running {
            package: name.into(),
            name: name.into(),
            uid,
            system,
            has_screen,
            in_use: false,
            memory: 50 << 20,
            swap: 0,
            cpu: 0,
        }
    }

    /// Looks once a minute, and returns the first plan with the minute it came at.
    fn first_plan(level: Level, apps: &mut [Running], work: impl Fn(&mut [Running])) -> (u32, Plan) {
        let (mut shrinker, start) = (Shrinker::default(), Instant::now());
        for minute in 0..60 {
            work(apps);
            if let Some(plan) = shrinker.next(level, apps, start + MINUTE * minute) {
                // The first look can't know yet whether an app works.
                if minute > 5 {
                    return (minute, plan);
                }
            }
        }
        panic!("nothing happened");
    }

    fn apps() -> Vec<Running> {
        vec![
            app("chat", 10_100, false, true),
            Running { in_use: true, ..app("video", 10_101, false, true) },
            app("gallery", 10_102, true, true),
            app("setup", 10_103, true, false),
            Running { memory: 1 << 20, ..app("small", 10_104, true, true) },
        ]
    }

    #[test]
    fn each_level_does_more() {
        let plan = |level| first_plan(level, &mut apps(), |_| {}).1;
        let ended = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(plan(Level::Light), Plan::default());
        assert_eq!(plan(Level::Moderate), Plan { end: ended(&[]), swap: vec![10_100, 10_102] });
        assert_eq!(plan(Level::Heavy), Plan { end: ended(&["chat"]), swap: vec![10_102, 10_103] });
    }

    #[test]
    fn leaves_busy_apps_alone() {
        let (_, plan) = first_plan(Level::Heavy, &mut apps(), |apps| {
            apps[0].cpu += 600;
            apps[3].cpu += 10;
        });
        assert_eq!(plan, Plan { end: vec![], swap: vec![10_102, 10_103] });
    }

    #[test]
    fn leaves_users_alone_that_something_needs() {
        let mut apps = vec![
            Running { in_use: true, ..app("services", 10_100, true, false) },
            app("framework", 10_100, true, false),
        ];
        assert_eq!(first_plan(Level::Heavy, &mut apps, |_| {}).1, Plan::default());
    }

    #[test]
    fn only_takes_apps_as_users() {
        assert_eq!(users(&instance(&[])).unwrap(), []);
        assert_eq!(users(&instance(&[10_100, 10_102])).unwrap(), [10_100, 10_102]);
        for bad in ["", "0", "1000", "10100-", "10100-1000", "../x", "-1"] {
            assert!(users(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn finds_the_memory_of_a_process() {
        assert_eq!(
            own_memory("7f00000000-7f00002000 rw-p 00000000 00:00 0      [anon:heap]"),
            Some((0x7f_0000_0000, 0x2000))
        );
        assert_eq!(own_memory("7f00000000-7f00002000 r-xp 00000000 08:01 12  /lib/x.so"), None);
        assert_eq!(own_memory("7f00000000-7f00002000 rw-s 00000000 00:01 12  /dev/x"), None);
        assert_eq!(own_memory(""), None);
    }
}
