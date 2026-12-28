// SPDX-License-Identifier: GPL-3.0-or-later
//! Entries for Android apps in the desktop's app menu.
//!
//! Names and icons come from the apps themselves, so nothing in them is trusted.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io,
    os::{fd::OwnedFd, unix::fs::FileExt},
    path::{Path, PathBuf},
};

use crate::{Result, files::replace_if_changed, waydroid::data_home};

const PLAY_STORE: &str = "com.android.vending";
const MAX_ICON: u64 = 1024 * 1024;
const MAX_LABEL: usize = 100;

/// Window app IDs and the names of menu entries are the same, so that desktops know which belong together.
pub fn app_id(package: &str) -> String {
    format!("{}.app.{package}", crate::dbus::NAME)
}

pub struct Launcher {
    entries: PathBuf,
    icons: PathBuf,
    program: String,
    /// Whether apps that came with Android are in the menu, unless the user has chosen otherwise for one.
    system_shown: bool,
    apps: Apps,
    /// The apps Android has listed since the last `finish`.
    listed: Apps,
}

type Apps = BTreeMap<String, Details>;

#[derive(Clone, PartialEq)]
struct Details {
    name: String,
    system: bool,
    abi: String,
}

pub struct App {
    pub package: String,
    pub name: String,
    pub icon: PathBuf,
    /// Came with Android.
    pub system: bool,
    /// Android's name for the kind of processor it's made for, or empty if it runs on any.
    pub abi: String,
    /// Is in the app menu.
    pub shown: bool,
}

impl Launcher {
    pub fn new(system_shown: bool) -> Result<Self> {
        let data = data_home()?;
        let launcher = Self {
            entries: data.join("applications"),
            icons: data.join("apklander/icons"),
            program: program()?,
            system_shown,
            apps: Apps::new(),
            listed: Apps::new(),
        };
        fs::create_dir_all(&launcher.entries)?;
        fs::create_dir_all(&launcher.icons)?;
        Ok(launcher)
    }

    /// Adds an app or updates it. Apps that are hidden from the menu get an entry too, because their windows need
    /// it for a name and icon.
    pub fn add(
        &mut self,
        package: &str,
        label: &str,
        system: bool,
        abi: String,
        icon: OwnedFd,
    ) -> Result<()> {
        if !is_package_name(package) {
            return Err(format!("{package:?} isn't a valid package name").into());
        }
        // Even if something below fails, an older entry still works.
        self.listed.insert(package.into(), Details { name: clean_name(label, package), system, abi });
        replace_if_changed(&self.icon(package), &read_icon(icon)?)?;
        self.write_entry(package, clean_name(label, package), system, self.choice(package, system))?;
        self.hide_waydroid_entry(package, &clean_name(label, package))
    }

    /// Waydroid adds every app to the menu as well, and those entries open Android's whole screen. It may only do so
    /// after this, but then it keeps what the file already says about being hidden.
    fn hide_waydroid_entry(&self, package: &str, name: &str) -> Result<()> {
        let path = self.entries.join(format!("waydroid.{package}.desktop"));
        let entry = match fs::read_to_string(&path) {
            Ok(entry) => hide(&entry),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                Some(format!("[Desktop Entry]\nNoDisplay=true\nType=Application\nName={}\n", escape(name)))
            }
            Err(error) => return Err(error.into()),
        };
        entry.map_or(Ok(()), |entry| Ok(replace_if_changed(&path, entry.as_bytes())?))
    }

    /// Shows the apps that came with Android in the menu or hides them. Returns whether that changed anything.
    pub fn show_system(&mut self, shown: bool) -> Result<bool> {
        if self.system_shown == shown {
            return Ok(false);
        }
        self.system_shown = shown;
        for (package, details) in self.apps.iter().filter(|(_, details)| details.system) {
            self.write_entry(package, details.name.clone(), true, self.choice(package, true))?;
        }
        Ok(true)
    }

    /// Android has listed every app, so entries of any others are removed.
    pub fn finish(&mut self) -> Result<()> {
        self.apps = std::mem::take(&mut self.listed);
        remove_others(&self.entries, &app_id(""), ".desktop", &self.apps)?;
        remove_others(&self.icons, "", ".png", &self.apps)?;
        Ok(())
    }

    pub fn apps(&self) -> impl Iterator<Item = App> {
        self.apps.iter().map(|(package, details)| App {
            package: package.clone(),
            name: details.name.clone(),
            icon: self.icon(package),
            system: details.system,
            abi: details.abi.clone(),
            shown: self
                .choice(package, details.system)
                .unwrap_or(self.is_shown_by_default(package, details.system)),
        })
    }

    pub fn has(&self, package: &str) -> bool {
        self.apps.contains_key(package)
    }

    pub fn show(&mut self, package: &str, shown: bool) -> Result<()> {
        let Details { name, system, .. } =
            self.apps.get(package).ok_or(format!("{package} isn't installed"))?;
        // Choosing what it would be anyway makes it follow the setting again.
        let choice = Some(shown).filter(|shown| *shown != self.is_shown_by_default(package, *system));
        self.write_entry(package, name.clone(), *system, choice)
    }

    fn write_entry(&self, package: &str, name: String, system: bool, choice: Option<bool>) -> Result<()> {
        let shown = choice.unwrap_or(self.is_shown_by_default(package, system));
        let entry = entry(package, &name, !shown, choice.is_some(), &self.icon(package), &self.program);
        Ok(replace_if_changed(&self.entry(package), entry.as_bytes())?)
    }

    /// Google Play comes with Android as well, but only because somebody wanted it.
    fn is_shown_by_default(&self, package: &str, system: bool) -> bool {
        !system || self.system_shown || package == PLAY_STORE
    }

    /// Whether the user wants to see this app in the menu. `None` if they haven't chosen.
    fn choice(&self, package: &str, system: bool) -> Option<bool> {
        choice(&fs::read_to_string(self.entry(package)).ok()?, system)
    }

    fn entry(&self, package: &str) -> PathBuf {
        self.entries.join(app_id(package) + ".desktop")
    }

    fn icon(&self, package: &str) -> PathBuf {
        self.icons.join(format!("{package}.png"))
    }
}

/// Apps choose their own names. A line break in one could add another line to a menu entry.
pub fn clean_name(label: &str, package: &str) -> String {
    let name: String = label.chars().filter(|c| !c.is_control()).take(MAX_LABEL).collect();
    let name = name.trim();
    if name.is_empty() { package.into() } else { name.into() }
}

/// How menu entries start this program: by name if that finds it, because the name survives updates.
fn program() -> Result<String> {
    let path = std::env::current_exe()?;
    let name = "apklander";
    let found = std::env::var_os("PATH")
        .and_then(|dirs| std::env::split_paths(&dirs).map(|dir| dir.join(name)).find(|file| file.is_file()))
        .and_then(|file| file.canonicalize().ok());
    if found.as_deref() == Some(&path) {
        return Ok(name.into());
    }
    Ok(path.to_str().ok_or("this program's path isn't valid text")?.into())
}

pub fn is_package_name(name: &str) -> bool {
    name.len() <= 200
        && name.contains('.')
        && name.split('.').all(|part| {
            part.starts_with(|c: char| c.is_ascii_alphabetic())
                && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

pub fn read_icon(icon: OwnedFd) -> Result<Vec<u8>> {
    let file = File::from(icon);
    let info = file.metadata()?;
    // Reading anything else, such as a pipe, could wait forever.
    if !info.is_file() || info.len() > MAX_ICON {
        return Err("the icon isn't a small file".into());
    }
    let mut data = vec![0; info.len() as usize];
    file.read_exact_at(&mut data, 0)?;
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("the icon isn't a PNG image".into());
    }
    Ok(data)
}

fn entry(package: &str, name: &str, hidden: bool, chosen: bool, icon: &Path, program: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nIcon={}\nExec={} run --notify {package}\n\
         StartupNotify=true\nStartupWMClass={}\nCategories=X-APKLander;\nNoDisplay={hidden}\n{CHOSEN}{chosen}\n",
        escape(name),
        escape(&icon.to_string_lossy()),
        escape(&quote(program)),
        app_id(package),
    )
}

/// Marks entries that the user has shown or hidden.
const CHOSEN: &str = "X-APKLander-Chosen=";

/// Whether the user wants to see the app of this entry. `None` if they haven't chosen.
fn choice(entry: &str, system: bool) -> Option<bool> {
    let get = |key| entry.lines().find_map(|line| line.strip_prefix(key)?.trim().parse::<bool>().ok());
    let hidden = get("NoDisplay=")?;
    // Entries of older versions don't say it. Back then, exactly the apps that came with Android started out hidden.
    get(CHOSEN).unwrap_or(hidden != system).then_some(!hidden)
}

/// Hides an entry from the menu. `None` if it already says whether it's hidden, because people can choose that.
fn hide(entry: &str) -> Option<String> {
    const GROUP: &str = "[Desktop Entry]\n";
    let start = entry.find(GROUP)? + GROUP.len();
    let mut lines = entry[start..].lines().take_while(|line| !line.starts_with('['));
    if lines.any(|line| line.split('=').next().is_some_and(|key| key.trim() == "NoDisplay")) {
        return None;
    }
    Some(format!("{}NoDisplay=true\n{}", &entry[..start], &entry[start..]))
}

/// Backslashes start escape sequences in desktop entries.
fn escape(value: &str) -> String {
    value.replace('\\', r"\\")
}

/// Quotes an argument for `Exec`. This isn't the shell's syntax.
fn quote(argument: &str) -> String {
    let argument = argument.replace('%', "%%");
    if !argument.contains(|c: char| c.is_whitespace() || r#""'\><~|&;$*?#()`"#.contains(c)) {
        return argument;
    }
    let mut quoted = String::from('"');
    for c in argument.chars() {
        if r#""`$\"#.contains(c) {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted + "\""
}

/// Removes files named `prefix`, package, `suffix`, unless the package is one of `keep`.
fn remove_others(folder: &Path, prefix: &str, suffix: &str, keep: &Apps) -> io::Result<()> {
    for file in fs::read_dir(folder)? {
        let file = file?;
        let name = file.file_name();
        let package = name
            .to_str()
            .and_then(|name| name.strip_prefix(prefix))
            .and_then(|name| name.strip_suffix(suffix));
        if package.is_some_and(|package| is_package_name(package) && !keep.contains_key(package)) {
            fs::remove_file(file.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest";

    fn icon(folder: &Path, contents: &[u8]) -> OwnedFd {
        let path = folder.join("icon");
        fs::write(&path, contents).unwrap();
        File::open(path).unwrap().into()
    }

    fn files(folder: &Path) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(folder).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_name_cannot_add_lines_or_escapes() {
        let name = clean_name("Nice\nExec=evil\r \\n", "org.example");
        let entry = entry("org.example", &name, false, false, Path::new("/i.png"), "apklander");
        assert!(entry.contains("\nName=NiceExec=evil \\\\n\n"), "{entry}");
        assert_eq!(entry.lines().filter(|line| line.starts_with("Exec=")).count(), 1);
        assert!(entry.contains("\nExec=apklander run --notify org.example\n"));
    }

    #[test]
    fn package_names_cannot_leave_the_folder() {
        assert!(is_package_name("org.videolan.vlc") && is_package_name("com.a_b.C3"));
        for bad in ["", "vlc", "../a.b", "a/b.c", "a..b", ".a.b", "a.b;c", "a.b c", "a.%u", "a.1b", "a.b\n"] {
            assert!(!is_package_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn quotes_programs() {
        assert_eq!(quote("/usr/bin/apklander"), "/usr/bin/apklander");
        assert_eq!(quote("/my apps/100%/a"), "\"/my apps/100%%/a\"");
        assert_eq!(quote(r#"/a$b"c\d"#), r#""/a\$b\"c\\d""#);
    }

    #[test]
    fn keeps_choices_from_older_versions() {
        assert_eq!(choice("NoDisplay=true", true), None);
        assert_eq!(choice("NoDisplay=false", false), None);
        assert_eq!(choice("NoDisplay=false", true), Some(true));
        assert_eq!(choice("NoDisplay=true", false), Some(false));
    }

    #[test]
    fn hides_entries() {
        let action = "[Desktop Action a]\nNoDisplay=false\n";
        let entry = format!("[Desktop Entry]\nName=One\n\n{action}");
        let hidden = format!("[Desktop Entry]\nNoDisplay=true\nName=One\n\n{action}");
        assert_eq!(hide(&entry), Some(hidden.clone()));
        assert_eq!(hide(&hidden), None);
        assert_eq!(hide("[Desktop Entry]\nName=One\nNoDisplay = false\n"), None);
        assert_eq!(hide("something else"), None);
    }

    #[test]
    fn follows_the_list_of_apps() {
        let folder = std::env::temp_dir().join(format!("apklander-test-{}", std::process::id()));
        let (entries, icons) = (folder.join("applications"), folder.join("icons"));
        fs::create_dir_all(&entries).unwrap();
        fs::create_dir_all(&icons).unwrap();
        fs::write(entries.join("firefox.desktop"), "").unwrap();
        let mut launcher = Launcher {
            entries: entries.clone(),
            icons: icons.clone(),
            program: "apklander".into(),
            system_shown: false,
            apps: Apps::new(),
            listed: Apps::new(),
        };
        // Waydroid already has an entry for one of them.
        let waydroid = ["waydroid.org.one.desktop", "waydroid.org.two.desktop"];
        fs::write(entries.join(waydroid[0]), "[Desktop Entry]\nExec=waydroid\n").unwrap();
        launcher.add("org.one", "One", false, String::new(), icon(&folder, PNG)).unwrap();
        launcher.add("org.two", "Two", true, String::new(), icon(&folder, PNG)).unwrap();
        launcher.finish().unwrap();
        let (one, two) = (app_id("org.one") + ".desktop", app_id("org.two") + ".desktop");
        assert_eq!(files(&entries), ["firefox.desktop", &one, &two, waydroid[0], waydroid[1]]);
        let hidden =
            |name: &str| fs::read_to_string(entries.join(name)).unwrap().contains("\nNoDisplay=true\n");
        assert!(waydroid.iter().all(|name| hidden(name)));
        assert_eq!((hidden(&one), hidden(&two)), (false, true));

        // The setting is about apps that came with Android, unless the user has chosen something for one.
        assert!(launcher.show_system(true).unwrap() && !launcher.show_system(true).unwrap());
        assert_eq!((hidden(&one), hidden(&two)), (false, false));
        launcher.show("org.two", false).unwrap();
        launcher.show_system(false).unwrap();
        launcher.show_system(true).unwrap();
        assert!(hidden(&two));
        launcher.show("org.two", true).unwrap();
        launcher.show_system(false).unwrap();
        assert!(hidden(&two));

        // The user's choice stays, while the rest is updated.
        launcher.show("org.two", true).unwrap();
        assert!(launcher.show("org.three", true).is_err());
        launcher.add("org.two", "New name", true, String::new(), icon(&folder, PNG)).unwrap();
        assert!(!hidden(&two));
        assert!(fs::read_to_string(entries.join(&two)).unwrap().contains("\nName=New name\n"));

        launcher.listed.clear();

        // An icon that can't be used is an error, but the app is still installed.
        assert!(launcher.add("org.one", "One", false, String::new(), icon(&folder, b"<svg>")).is_err());
        launcher.finish().unwrap();
        // Waydroid removes its own entries.
        assert_eq!(files(&entries), ["firefox.desktop", &one, waydroid[0], waydroid[1]]);
        assert_eq!(files(&icons), ["org.one.png"]);
        fs::remove_dir_all(folder).unwrap();
    }
}
