// SPDX-License-Identifier: GPL-3.0-or-later
//! Entries for Android apps in the desktop's app menu.
//!
//! Names and icons come from the apps themselves, so nothing in them is trusted.

use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    os::{
        fd::OwnedFd,
        unix::fs::{FileExt, PermissionsExt},
    },
    path::{Path, PathBuf},
};

use crate::{Result, waydroid::data_home};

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
    /// The apps Android has listed since the last `finish`.
    listed: BTreeSet<String>,
}

impl Launcher {
    pub fn new() -> Result<Self> {
        let data = data_home()?;
        let launcher = Self {
            entries: data.join("applications"),
            icons: data.join("apklander/icons"),
            program: program()?,
            listed: BTreeSet::new(),
        };
        fs::create_dir_all(&launcher.entries)?;
        fs::create_dir_all(&launcher.icons)?;
        Ok(launcher)
    }

    /// Adds an app or updates it. `hidden` apps aren't in the menu, but their windows still get a name and icon.
    /// If the entry already exists, it stays hidden or visible, because the user may have changed that.
    pub fn add(&mut self, package: &str, label: &str, hidden: bool, icon: OwnedFd) -> Result<()> {
        if !is_package_name(package) {
            return Err(format!("{package:?} isn't a valid package name").into());
        }
        // Even if something below fails, an older entry still works.
        self.listed.insert(package.to_string());
        let icon_path = self.icons.join(format!("{package}.png"));
        write_if_changed(&icon_path, &read_icon(icon)?)?;
        let path = self.entries.join(app_id(package) + ".desktop");
        let hidden = fs::read_to_string(&path).ok().and_then(|old| is_hidden(&old)).unwrap_or(hidden);
        write_if_changed(&path, entry(package, label, hidden, &icon_path, &self.program).as_bytes())?;
        Ok(())
    }

    /// Android has listed every app, so entries of any others are removed.
    pub fn finish(&mut self) -> Result<()> {
        let listed = std::mem::take(&mut self.listed);
        remove_others(&self.entries, &app_id(""), ".desktop", &listed)?;
        remove_others(&self.icons, "", ".png", &listed)?;
        Ok(())
    }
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

fn is_package_name(name: &str) -> bool {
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

fn entry(package: &str, label: &str, hidden: bool, icon: &Path, program: &str) -> String {
    // A line break in a name could otherwise add its own Exec line.
    let label: String = label.chars().filter(|c| !c.is_control()).take(MAX_LABEL).collect();
    let label = match label.trim() {
        "" => package,
        label => label,
    };
    format!(
        "[Desktop Entry]\nType=Application\nName={}\nIcon={}\nExec={} run --notify {package}\n\
         StartupNotify=true\nStartupWMClass={}\nCategories=X-APKLander;\nNoDisplay={hidden}\n",
        escape(label),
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

/// Replaces the file in one step, so that nobody sees half of it. Desktops reload changed entries, so files
/// that are already right are left alone.
fn write_if_changed(path: &Path, contents: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|old| old == contents) {
        return Ok(());
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".new");
    fs::write(&temporary, contents)?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))?;
    fs::rename(&temporary, path)
}

/// Removes files named `prefix`, package, `suffix`, unless the package is one of `keep`.
fn remove_others(folder: &Path, prefix: &str, suffix: &str, keep: &BTreeSet<String>) -> io::Result<()> {
    for file in fs::read_dir(folder)? {
        let file = file?;
        let name = file.file_name();
        let package = name
            .to_str()
            .and_then(|name| name.strip_prefix(prefix))
            .and_then(|name| name.strip_suffix(suffix));
        if package.is_some_and(|package| is_package_name(package) && !keep.contains(package)) {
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
        let entry = entry("org.example", "Nice\nExec=evil\r \\n", false, Path::new("/i.png"), "apklander");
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
            listed: BTreeSet::new(),
        };
        launcher.add("org.one", "One", false, icon(&folder, PNG)).unwrap();
        launcher.add("org.two", "Two", true, icon(&folder, PNG)).unwrap();
        launcher.finish().unwrap();
        let (one, two) = (app_id("org.one") + ".desktop", app_id("org.two") + ".desktop");
        assert_eq!(files(&entries), ["firefox.desktop", &one, &two]);
        let hidden = |name| is_hidden(&fs::read_to_string(entries.join(name)).unwrap());
        assert_eq!((hidden(&one), hidden(&two)), (Some(false), Some(true)));

        // The user's choice stays, while the rest is updated.
        let shown = fs::read_to_string(entries.join(&two)).unwrap().replace("=true\n", "=false\n");
        fs::write(entries.join(&two), shown).unwrap();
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
