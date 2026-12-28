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
    apps: Apps,
    /// The apps Android has listed since the last `finish`.
    listed: Apps,
}

type Apps = BTreeMap<String, Details>;

#[derive(Clone, PartialEq)]
struct Details {
    name: String,
    system: bool,
}

pub struct App {
    pub package: String,
    pub name: String,
    pub icon: PathBuf,
    /// Came with Android.
    pub system: bool,
    /// Is in the app menu.
    pub shown: bool,
}

impl Launcher {
    pub fn new() -> Result<Self> {
        let data = data_home()?;
        let launcher = Self {
            entries: data.join("applications"),
            icons: data.join("apklander/icons"),
            program: program()?,
            apps: Apps::new(),
            listed: Apps::new(),
        };
        fs::create_dir_all(&launcher.entries)?;
        fs::create_dir_all(&launcher.icons)?;
        Ok(launcher)
    }

    /// Adds an app or updates it. Apps that came with Android start out hidden from the menu, but their windows
    /// still get a name and icon. After that it's up to the user whether an app is in the menu.
    pub fn add(&mut self, package: &str, label: &str, system: bool, icon: OwnedFd) -> Result<()> {
        if !is_package_name(package) {
            return Err(format!("{package:?} isn't a valid package name").into());
        }
        // Even if something below fails, an older entry still works.
        self.listed.insert(package.into(), Details { name: clean_name(label, package), system });
        replace_if_changed(&self.icon(package), &read_icon(icon)?)?;
        let shown = self.is_shown(package).unwrap_or(!system);
        self.write_entry(package, clean_name(label, package), shown)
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
            shown: self.is_shown(package).unwrap_or(false),
        })
    }

    pub fn has(&self, package: &str) -> bool {
        self.apps.contains_key(package)
    }

    pub fn show(&mut self, package: &str, shown: bool) -> Result<()> {
        let details = self.apps.get(package).ok_or_else(|| format!("{package} isn't installed"))?;
        self.write_entry(package, details.name.clone(), shown)
    }

    fn write_entry(&self, package: &str, name: String, shown: bool) -> Result<()> {
        let entry = entry(package, &name, !shown, &self.icon(package), &self.program);
        Ok(replace_if_changed(&self.entry(package), entry.as_bytes())?)
    }

    fn is_shown(&self, package: &str) -> Option<bool> {
        fs::read_to_string(self.entry(package)).ok().and_then(|entry| is_hidden(&entry)).map(|hidden| !hidden)
    }

    fn entry(&self, package: &str) -> PathBuf {
        self.entries.join(app_id(package) + ".desktop")
    }

    fn icon(&self, package: &str) -> PathBuf {
        self.icons.join(format!("{package}.png"))
    }
}

/// Apps choose their own names. A line break in one could add another line to a menu entry.
fn clean_name(label: &str, package: &str) -> String {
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

fn read_icon(icon: OwnedFd) -> Result<Vec<u8>> {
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

fn entry(package: &str, name: &str, hidden: bool, icon: &Path, program: &str) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nIcon={}\nExec={} run --notify {package}\n\
         StartupNotify=true\nStartupWMClass={}\nCategories=X-APKLander;\nNoDisplay={hidden}\n",
        escape(name),
        escape(&icon.to_string_lossy()),
        escape(&quote(program)),
        app_id(package),
    )
}

/// Whether an entry is hidden, if it says so.
fn is_hidden(entry: &str) -> Option<bool> {
    entry.lines().find_map(|line| line.strip_prefix("NoDisplay=")).and_then(|value| value.trim().parse().ok())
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
        let entry = entry("org.example", &name, false, Path::new("/i.png"), "apklander");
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
            apps: Apps::new(),
            listed: Apps::new(),
        };
        launcher.add("org.one", "One", false, icon(&folder, PNG)).unwrap();
        launcher.add("org.two", "Two", true, icon(&folder, PNG)).unwrap();
        launcher.finish().unwrap();
        let (one, two) = (app_id("org.one") + ".desktop", app_id("org.two") + ".desktop");
        assert_eq!(files(&entries), ["firefox.desktop", &one, &two]);
        let hidden = |name| is_hidden(&fs::read_to_string(entries.join(name)).unwrap());
        assert_eq!((hidden(&one), hidden(&two)), (Some(false), Some(true)));

        // The user's choice stays, while the rest is updated.
        launcher.show("org.two", true).unwrap();
        assert!(launcher.show("org.three", true).is_err());
        launcher.add("org.two", "New name", true, icon(&folder, PNG)).unwrap();
        assert_eq!(hidden(&two), Some(false));
        assert!(fs::read_to_string(entries.join(&two)).unwrap().contains("\nName=New name\n"));

        launcher.listed.clear();

        // An icon that can't be used is an error, but the app is still installed.
        assert!(launcher.add("org.one", "One", false, icon(&folder, b"<svg>")).is_err());
        launcher.finish().unwrap();
        assert_eq!(files(&entries), ["firefox.desktop", &one]);
        assert_eq!(files(&icons), ["org.one.png"]);
        fs::remove_dir_all(folder).unwrap();
    }
}
