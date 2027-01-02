// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings file, `config.toml`. The command line and the panel change it, and so can the user.

use std::{
    borrow::Cow,
    collections::BTreeSet,
    fmt, fs, io,
    path::{Path, PathBuf},
};

use toml_edit::{DocumentMut, Item, Table, value};

use crate::{Result, files, launcher::is_package_name, waydroid::Videos};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Switch(bool),
    Number(f64),
    Text(Cow<'static, str>),
}

pub enum Kind {
    Switch,
    Number {
        min: f64,
        max: f64,
    },
    Choice(&'static [&'static str]),
    /// "host", or a name like "Europe/Berlin".
    TimeZone,
    /// A whole number, or this word.
    Count {
        or: &'static str,
        min: f64,
        max: f64,
    },
}

pub struct Setting {
    /// The table and the name in it, separated by a dot. For apps, only the name.
    pub key: &'static str,
    pub kind: Kind,
    pub default: Value,
    pub help: &'static str,
}

const ON: Value = Value::Switch(true);

pub const SETTINGS: &[Setting] = &[
    Setting {
        key: DARK_MODE,
        kind: Kind::Choice(&["desktop", "on", "off"]),
        default: Value::Text(Cow::Borrowed("desktop")),
        help: "Dark apps, or the same as the desktop",
    },
    Setting {
        key: "appearance.text_size",
        kind: Kind::Number { min: 0.8, max: 2.0 },
        default: Value::Number(1.0),
        help: "Size of text in apps",
    },
    Setting {
        key: "appearance.timezone",
        kind: Kind::TimeZone,
        default: Value::Text(Cow::Borrowed("host")),
        help: "Time zone of apps, or the same as this computer",
    },
    Setting {
        key: "appearance.icon_badge",
        kind: Kind::Switch,
        default: ON,
        help: "Mark the icons of Android apps",
    },
    Setting {
        key: SYSTEM_APPS,
        kind: Kind::Switch,
        default: Value::Switch(false),
        help: "Show the apps that came with Android in the app menu",
    },
    Setting {
        key: CLIPBOARD,
        kind: Kind::Choice(&["both", "to_apps", "from_apps", "off"]),
        default: Value::Text(Cow::Borrowed("both")),
        help: "Which way copied text is shared between the desktop and apps",
    },
    Setting {
        key: NOTIFICATIONS,
        kind: Kind::Switch,
        default: ON,
        help: "Show the notifications of apps on the desktop",
    },
    Setting {
        key: RIGHT_CLICK,
        kind: Kind::Choice(&["hold", "mouse"]),
        default: Value::Text(Cow::Borrowed("hold")),
        help: "Send a right click as a finger held down, or as a mouse button",
    },
    Setting {
        key: "devices.microphone",
        kind: Kind::Switch,
        default: ON,
        help: "Let apps use the microphone",
    },
    Setting { key: "devices.camera", kind: Kind::Switch, default: ON, help: "Let apps use the camera" },
    Setting {
        key: "devices.location",
        kind: Kind::Switch,
        default: ON,
        help: "Let apps ask for the location",
    },
    Setting { key: "network.internet", kind: Kind::Switch, default: ON, help: "Let apps use the network" },
    Setting {
        key: CORES,
        kind: Kind::Count { or: "all", min: 1.0, max: 9999.0 },
        default: Value::Text(Cow::Borrowed("all")),
        help: "How many CPU cores Android may use",
    },
    Setting {
        key: VIDEO,
        kind: Kind::Choice(&["1080p", "1440p", "2160p"]),
        default: Value::Text(Cow::Borrowed("1080p")),
        help: "Highest video quality for apps. Android has to restart for this",
    },
    Setting {
        key: VIDEO_ON_CHIP,
        kind: Kind::Switch,
        default: ON,
        help: "Let the graphics chip decode videos if it can. Android has to restart for this",
    },
    Setting {
        key: SAVE_MEMORY,
        kind: Kind::Choice(&["off", "light", "moderate", "heavy"]),
        default: Value::Text(Cow::Borrowed("light")),
        help: "How much memory to take back from Android while it's awake. heavy also ends closed apps",
    },
    Setting {
        key: SLEEP_AFTER,
        kind: MINUTES,
        default: Value::Number(1.0),
        help: "Minutes without an app until Android sleeps. Messages only arrive while it's awake",
    },
    Setting {
        key: SLEEP_ON_BATTERY,
        kind: Kind::Switch,
        default: Value::Switch(false),
        help: "On battery power, sleep as soon as no app is open",
    },
    Setting {
        key: HIBERNATE_AFTER,
        kind: MINUTES,
        default: Value::Number(10.0),
        help: "Minutes asleep until Android's memory moves to swap",
    },
    Setting {
        key: STOP_AFTER,
        kind: MINUTES,
        default: Value::Text(Cow::Borrowed("never")),
        help: "Minutes asleep until Android stops",
    },
];

/// Up to a week. 0 is right away.
const MINUTES: Kind = Kind::Count { or: "never", min: 0.0, max: 10080.0 };

pub const CORES: &str = "performance.cores";
pub const VIDEO: &str = "performance.video";
pub const VIDEO_ON_CHIP: &str = "performance.video_on_chip";
pub const SAVE_MEMORY: &str = "performance.save_memory";
pub const SLEEP_AFTER: &str = "hibernation.sleep_after";
pub const SLEEP_ON_BATTERY: &str = "hibernation.sleep_on_battery";
pub const HIBERNATE_AFTER: &str = "hibernation.after";
pub const STOP_AFTER: &str = "hibernation.stop_after";
pub const CLIPBOARD: &str = "sharing.clipboard";
pub const DARK_MODE: &str = "appearance.dark_mode";
pub const NOTIFICATIONS: &str = "sharing.notifications";
pub const RIGHT_CLICK: &str = "input.right_click";
pub const SYSTEM_APPS: &str = "appearance.system_apps";

/// Settings of a single app, in `[apps."package.name"]`.
pub const APP_SETTINGS: &[Setting] = &[
    Setting { key: "internet", kind: Kind::Switch, default: ON, help: "Let this app use the network" },
    Setting {
        key: "notifications",
        kind: Kind::Switch,
        default: ON,
        help: "Let this app send notifications",
    },
    Setting { key: "enabled", kind: Kind::Switch, default: ON, help: "Turn this app off, but keep its data" },
];

/// Settings in this file apply to everyone on this computer and can't be changed by them. Same format.
pub const FIXED: &str = "/etc/apklander/config.toml";

pub struct Config {
    path: PathBuf,
    document: DocumentMut,
    fixed: DocumentMut,
}

impl PartialEq for Config {
    fn eq(&self, other: &Self) -> bool {
        let text = |config: &Self| (config.document.to_string(), config.fixed.to_string());
        text(self) == text(other)
    }
}

/// Where a setting is in the file.
struct Place<'a> {
    setting: &'static Setting,
    tables: Vec<&'a str>,
    name: &'a str,
}

impl Config {
    pub fn load() -> Result<Self> {
        let path = path()?;
        Ok(Self { document: read(&path)?, fixed: read(Path::new(FIXED))?, path })
    }

    /// The setting's value, or its default if the files don't have a usable one.
    pub fn get(&self, key: &str) -> Result<Value> {
        let place = find(key)?;
        let value = place.value(&self.fixed).or_else(|| place.value(&self.document));
        Ok(value.unwrap_or(place.setting.default.clone()))
    }

    pub fn is_fixed(&self, key: &str) -> bool {
        find(key).is_ok_and(|place| place.value(&self.fixed).is_some())
    }

    /// The names of all fixed settings.
    pub fn fixed(&self) -> Vec<String> {
        entries(&self.fixed).into_iter().map(|(key, _)| key).filter(|key| self.is_fixed(key)).collect()
    }

    pub fn is_on(&self, key: &str) -> bool {
        matches!(self.get(key), Ok(Value::Switch(true)))
    }

    /// Which videos apps may play.
    pub fn videos(&self) -> Videos {
        let value = self.get(VIDEO).map(|value| value.to_string()).unwrap_or_default();
        Videos {
            height: value.trim_end_matches('p').parse().unwrap_or(1080),
            on_chip: self.is_on(VIDEO_ON_CHIP),
        }
    }

    /// The apps for which this is turned off.
    pub fn apps_without<'a>(&'a self, setting: &str) -> impl Iterator<Item = &'a str> {
        self.apps().filter(move |app| !self.is_on(&format!("apps.{app}.{setting}")))
    }

    /// The apps that have settings of their own.
    pub fn apps(&self) -> impl Iterator<Item = &str> {
        let tables =
            [&self.document, &self.fixed].into_iter().filter_map(|file| file.get("apps")?.as_table_like());
        tables.flat_map(|apps| apps.iter()).map(|(name, _)| name).collect::<BTreeSet<_>>().into_iter()
    }

    /// Changes a setting and saves the file. Comments and everything else in it stay.
    pub fn set(&mut self, key: &str, new: &Value) -> Result<()> {
        let place = find(key)?;
        place.setting.check(new)?;
        if self.is_fixed(key) {
            return Err(format!("{key} is part of this computer's configuration, in {FIXED}").into());
        }
        let old = self.document.clone();
        let mut table = self.document.as_table_mut();
        for (depth, name) in place.tables.iter().enumerate() {
            let is_last = depth + 1 == place.tables.len();
            table = table
                .entry(name)
                .or_insert_with(|| {
                    let mut table = Table::new();
                    // Leaves out an empty [apps] line.
                    table.set_implicit(!is_last);
                    Item::Table(table)
                })
                .as_table_mut()
                .ok_or_else(|| format!("\"{name}\" isn't written as a table in {}", self.path.display()))?;
        }
        let item = match new {
            Value::Switch(on) => value(*on),
            Value::Number(number) if matches!(place.setting.kind, Kind::Count { .. }) => {
                value(*number as i64)
            }
            Value::Number(number) => value(*number),
            Value::Text(text) => value(text.as_ref()),
        };
        match table.get_mut(place.name).and_then(Item::as_value_mut) {
            // Keeps a comment after the value.
            Some(existing) => {
                let decor = existing.decor().clone();
                *existing = item.into_value().expect("it was just made from a value");
                *existing.decor_mut() = decor;
            }
            None => drop(table.insert(place.name, item)),
        }
        self.save().inspect_err(|_| self.document = old)
    }

    fn save(&self) -> Result<()> {
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        // The file can be a link into a folder of dotfiles, or to a read-only file made by NixOS.
        let path = self.path.canonicalize().unwrap_or_else(|_| self.path.clone());
        files::replace(&path, self.document.to_string().as_bytes())
            .map_err(|e| format!("can't change {}: {e}", path.display()).into())
    }

    /// What is wrong with the files, for the user.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for (path, document) in [(Path::new(FIXED), &self.fixed), (&self.path, &self.document)] {
            for (key, item) in entries(document) {
                let problem = match find(&key) {
                    Ok(place) if place.setting.read(item).is_some() => continue,
                    Ok(place) => format!("{key} should be {}", place.setting.kind),
                    Err(error) => error.to_string(),
                };
                problems.push(format!("{}: {problem}", path.display()));
            }
        }
        problems
    }
}

impl Place<'_> {
    fn value(&self, document: &DocumentMut) -> Option<Value> {
        let mut table = document.as_item();
        for name in &self.tables {
            table = table.get(name)?;
        }
        self.setting.read(table.get(self.name)?)
    }
}

fn read(path: &Path) -> Result<DocumentMut> {
    let text = match fs::read_to_string(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        result => result.map_err(|e| format!("can't read {}: {e}", path.display()))?,
    };
    text.parse().map_err(|e| format!("{} has a mistake:\n{e}", path.display()).into())
}

/// Everything a file sets, with names like "devices.camera" and "apps.org.example.chat.internet".
fn entries(document: &DocumentMut) -> Vec<(String, &Item)> {
    let mut entries = Vec::new();
    for (table, items) in document.iter() {
        let Some(items) = items.as_table_like() else {
            entries.push((table.into(), items));
            continue;
        };
        for (name, item) in items.iter() {
            match item.as_table_like().filter(|_| table == "apps") {
                Some(app) => {
                    entries.extend(app.iter().map(|(key, item)| (format!("apps.{name}.{key}"), item)))
                }
                None => entries.push((format!("{table}.{name}"), item)),
            }
        }
    }
    entries
}

fn find(key: &str) -> Result<Place<'_>> {
    let unknown = || format!("there is no setting called {key}");
    if let Some((package, name)) = key.strip_prefix("apps.").and_then(|rest| rest.rsplit_once('.')) {
        let setting = APP_SETTINGS.iter().find(|s| s.key == name).ok_or_else(unknown)?;
        if !is_package_name(package) {
            return Err(format!("{package:?} isn't a valid package name").into());
        }
        return Ok(Place { setting, tables: vec!["apps", package], name });
    }
    let setting = SETTINGS.iter().find(|setting| setting.key == key).ok_or_else(unknown)?;
    let (table, name) = setting.key.split_once('.').ok_or_else(unknown)?;
    Ok(Place { setting, tables: vec![table], name })
}

/// Turns text from the command line into a value for this setting.
pub fn parse(key: &str, text: &str) -> Result<Value> {
    let setting = find(key)?.setting;
    let value = match setting.kind {
        Kind::Switch => match text {
            "true" | "on" | "yes" => Some(Value::Switch(true)),
            "false" | "off" | "no" => Some(Value::Switch(false)),
            _ => None,
        },
        Kind::Number { .. } => text.parse().ok().map(Value::Number),
        Kind::Count { or, .. } if text != or => text.parse().ok().map(Value::Number),
        Kind::Choice(_) | Kind::TimeZone | Kind::Count { .. } => Some(Value::Text(text.to_string().into())),
    };
    let value = value.ok_or_else(|| format!("{key} should be {}", setting.kind))?;
    setting.check(&value)?;
    Ok(value)
}

impl Setting {
    fn check(&self, value: &Value) -> Result<()> {
        let fits = match (&self.kind, value) {
            (Kind::Switch, Value::Switch(_)) => true,
            (Kind::Number { min, max }, Value::Number(number)) => (*min..=*max).contains(number),
            (Kind::Choice(choices), Value::Text(text)) => choices.contains(&text.as_ref()),
            (Kind::TimeZone, Value::Text(name)) => {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c))
            }
            (Kind::Count { or, .. }, Value::Text(text)) => text == or,
            (Kind::Count { min, max, .. }, Value::Number(number)) => {
                (*min..=*max).contains(number) && number.fract() == 0.0
            }
            _ => false,
        };
        if fits { Ok(()) } else { Err(format!("{} should be {}", self.key, self.kind).into()) }
    }

    fn read(&self, item: &Item) -> Option<Value> {
        let value = match self.kind {
            Kind::Switch => Value::Switch(item.as_bool()?),
            Kind::Number { .. } => Value::Number(item.as_float().or(item.as_integer().map(|n| n as f64))?),
            Kind::Count { .. } if !item.is_str() => Value::Number(item.as_integer()? as f64),
            Kind::Choice(_) | Kind::TimeZone | Kind::Count { .. } => {
                Value::Text(item.as_str()?.to_string().into())
            }
        };
        self.check(&value).is_ok().then_some(value)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Switch(on) => write!(f, "{on}"),
            Self::Number(number) => write!(f, "{number}"),
            Self::Text(text) => f.write_str(text),
        }
    }
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Switch => f.write_str("true or false"),
            Self::Number { min, max } => write!(f, "a number from {min} to {max}"),
            Self::Choice(choices) => f.write_str(&choices.join(", ")),
            Self::TimeZone => f.write_str("host or a time zone like Europe/Berlin"),
            Self::Count { or, .. } => write!(f, "{or} or a number"),
        }
    }
}

/// `$XDG_CONFIG_HOME/apklander/config.toml`
pub fn path() -> Result<PathBuf> {
    let folder = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".config")))
        .ok_or("can't find the home folder")?;
    Ok(folder.join("apklander").join(Path::new(FILE_NAME)))
}

pub const FILE_NAME: &str = "config.toml";

#[cfg(test)]
mod tests {
    use super::*;

    fn config(text: &str) -> Config {
        Config {
            // Nobody can create a folder there.
            path: "/dev/null/config.toml".into(),
            document: text.parse().unwrap(),
            fixed: DocumentMut::new(),
        }
    }

    #[test]
    fn every_default_is_allowed() {
        for setting in SETTINGS.iter().chain(APP_SETTINGS) {
            setting.check(&setting.default).unwrap();
        }
    }

    #[test]
    fn unusable_values_become_the_default() {
        let config =
            config("[appearance]\ndark_mode = \"pink\"\ntext_size = 2\n[devices]\ncamera = \"no\"\nx = 1\n");
        assert_eq!(config.get("appearance.dark_mode").unwrap(), Value::Text("desktop".into()));
        assert_eq!(config.get("appearance.text_size").unwrap(), Value::Number(2.0));
        assert!(config.is_on("devices.camera"));
        assert!(config.get("devices.x").is_err());
        assert_eq!(config.problems().len(), 3, "{:?}", config.problems());
    }

    #[test]
    fn times_are_minutes_or_never() {
        let mut config = config("[hibernation]\nafter = \"never\"\nstop_after = 90\n");
        assert_eq!(config.get(HIBERNATE_AFTER).unwrap(), Value::Text("never".into()));
        assert_eq!(config.get(STOP_AFTER).unwrap(), Value::Number(90.0));
        assert_eq!(parse(STOP_AFTER, "never").unwrap(), Value::Text("never".into()));
        assert_eq!(parse(SLEEP_AFTER, "0").unwrap(), Value::Number(0.0));
        for wrong in ["-1", "1.5", "all", "10081", ""] {
            assert!(parse(STOP_AFTER, wrong).is_err(), "{wrong}");
        }
        // Without a decimal point, like people write it.
        config.path = std::env::temp_dir().join(format!("apklander-test-{}.toml", std::process::id()));
        config.set(HIBERNATE_AFTER, &parse(HIBERNATE_AFTER, "5").unwrap()).unwrap();
        std::fs::remove_file(&config.path).unwrap();
        assert!(config.document.to_string().contains("after = 5\n"), "{}", config.document);
    }

    #[test]
    fn fixed_settings_win_and_stay() {
        let mut config =
            config("[devices]\ncamera = true\nmicrophone = false\n[apps.\"a.b\"]\ninternet = false\n");
        config.fixed =
            "[devices]\ncamera = false\nlocation = 1\n[apps.\"c.d\"]\ninternet = false\n".parse().unwrap();
        assert!(!config.is_on("devices.camera") && !config.is_on("devices.microphone"));
        assert_eq!(config.fixed(), ["devices.camera", "apps.c.d.internet"]);
        assert_eq!(config.apps().collect::<Vec<_>>(), ["a.b", "c.d"]);
        let error = config.set("devices.camera", &Value::Switch(true)).unwrap_err().to_string();
        assert!(error.contains(FIXED), "{error}");
        // An unusable value doesn't fix anything.
        assert!(!config.is_fixed("devices.location"));
        assert_eq!(config.problems().len(), 1);
    }

    #[test]
    fn knows_which_videos_apps_may_play() {
        assert!(config("").videos().on_chip);
        assert!(!config("[performance]\nvideo_on_chip = false").videos().on_chip);
        assert_eq!(config("").videos().height, 1080);
        assert_eq!(config("[performance]\nvideo = \"2160p\"").videos().height, 2160);
        // Android's decoder can't do more.
        assert_eq!(config("[performance]\nvideo = \"4320p\"").videos().height, 1080);
    }

    #[test]
    fn cores_are_all_or_a_whole_number() {
        assert_eq!(config("").get(CORES).unwrap(), Value::Text("all".into()));
        assert_eq!(config("[performance]\ncores = 4").get(CORES).unwrap(), Value::Number(4.0));
        for bad in ["cores = 0", "cores = 2.5", "cores = \"4\"", "cores = true"] {
            assert_eq!(config(&format!("[performance]\n{bad}")).problems().len(), 1, "{bad}");
        }
        assert_eq!(parse(CORES, "all").unwrap(), Value::Text("all".into()));
        assert_eq!(parse(CORES, "3").unwrap(), Value::Number(3.0));
        assert!(parse(CORES, "1.5").is_err() && parse(CORES, "-1").is_err() && parse(CORES, "NaN").is_err());
    }

    #[test]
    fn keeps_what_the_user_wrote() {
        let folder = std::env::temp_dir().join(format!("apklander-config-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(FILE_NAME);
        fs::write(&path, "# Mine\n[devices]\ncamera = true # for calls\n").unwrap();
        let load = || Config { document: read(&path).unwrap(), path: path.clone(), ..config("") };
        let mut config = load();
        config.set("devices.camera", &Value::Switch(false)).unwrap();
        config.set(CORES, &Value::Number(4.0)).unwrap();
        config.set(CORES, &Value::Number(6.0)).unwrap();
        config.set("apps.org.example.chat.internet", &Value::Switch(false)).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "# Mine\n[devices]\ncamera = false # for calls\n\n[performance]\ncores = 6\n\n\
             [apps.\"org.example.chat\"]\ninternet = false\n"
        );
        let config = load();
        assert!(config.problems().is_empty());
        assert_eq!(config.apps().collect::<Vec<_>>(), ["org.example.chat"]);
        assert!(!config.is_on("apps.org.example.chat.internet") && config.is_on("apps.org.other.internet"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_failed_save_changes_nothing() {
        let mut config = config("");
        assert!(config.set("devices.camera", &Value::Switch(false)).is_err());
        assert!(config.is_on("devices.camera"));
    }

    #[test]
    fn checks_text_from_the_command_line() {
        assert_eq!(parse("devices.camera", "off").unwrap(), Value::Switch(false));
        assert!(parse("devices.camera", "maybe").is_err());
        assert!(parse("appearance.text_size", "9").is_err());
        assert!(parse("appearance.timezone", "Asia/Tokyo").is_ok());
        assert!(parse("appearance.timezone", "x; reboot").is_err());
        assert!(parse("apps.../x.internet", "off").is_err());
    }
}
