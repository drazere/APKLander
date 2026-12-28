// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings file, `config.toml`. The command line and the panel change it, and so can the user.

use std::{
    borrow::Cow,
    fmt, fs, io,
    path::{Path, PathBuf},
};

use toml_edit::{DocumentMut, Item, Table, value};

use crate::{Result, files, launcher::is_package_name};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Switch(bool),
    Number(f64),
    Text(Cow<'static, str>),
}

pub enum Kind {
    Switch,
    Number { min: f64, max: f64 },
    Choice(&'static [&'static str]),
    /// "host", or a name like "Europe/Berlin".
    TimeZone,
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
        key: "appearance.dark_mode",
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
    Setting { key: "devices.microphone", kind: Kind::Switch, default: ON, help: "Let apps use the microphone" },
    Setting { key: "devices.camera", kind: Kind::Switch, default: ON, help: "Let apps use the camera" },
    Setting { key: "devices.location", kind: Kind::Switch, default: ON, help: "Let apps ask for the location" },
    Setting { key: "network.internet", kind: Kind::Switch, default: ON, help: "Let apps use the network" },
];

/// Settings of a single app, in `[apps."package.name"]`.
pub const APP_SETTINGS: &[Setting] =
    &[Setting { key: "internet", kind: Kind::Switch, default: ON, help: "Let this app use the network" }];

pub struct Config {
    path: PathBuf,
    document: DocumentMut,
}

impl PartialEq for Config {
    fn eq(&self, other: &Self) -> bool {
        self.document.to_string() == other.document.to_string()
    }
}

/// Where a setting is in the file.
struct Place<'a> {
    setting: &'static Setting,
    tables: Vec<&'a str>,
    name: &'a str,
}

impl Config {
    pub fn load(path: PathBuf) -> Result<Self> {
        let text = match fs::read_to_string(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            result => result.map_err(|e| format!("can't read {}: {e}", path.display()))?,
        };
        let document = text.parse().map_err(|e| format!("{} has a mistake:\n{e}", path.display()))?;
        Ok(Self { path, document })
    }

    /// The setting's value, or its default if the file doesn't have a usable one.
    pub fn get(&self, key: &str) -> Result<Value> {
        let place = find(key)?;
        Ok(self.item(&place).and_then(|item| place.setting.read(item)).unwrap_or(place.setting.default.clone()))
    }

    pub fn is_on(&self, key: &str) -> bool {
        matches!(self.get(key), Ok(Value::Switch(true)))
    }

    /// The apps that have settings of their own.
    pub fn apps(&self) -> impl Iterator<Item = &str> {
        self.document.get("apps").and_then(Item::as_table_like).into_iter().flat_map(|apps| apps.iter()).map(|a| a.0)
    }

    /// Changes a setting and saves the file. Comments and everything else in it stay.
    pub fn set(&mut self, key: &str, new: &Value) -> Result<()> {
        let place = find(key)?;
        place.setting.check(new)?;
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

    /// What is wrong with the file, for the user.
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for (table, items) in self.document.iter() {
            let Some(items) = items.as_table_like() else {
                problems.push(format!("{table} should be a table"));
                continue;
            };
            for (name, item) in items.iter() {
                let nested = (table == "apps").then(|| item.as_table_like()).flatten();
                let settings: Vec<_> = match nested {
                    Some(app) => app.iter().map(|(key, item)| (format!("apps.{name}.{key}"), item)).collect(),
                    None => vec![(format!("{table}.{name}"), item)],
                };
                for (key, item) in settings {
                    match find(&key) {
                        Ok(place) if place.setting.read(item).is_some() => {}
                        Ok(place) => problems.push(format!("{key} should be {}", place.setting.kind)),
                        Err(error) => problems.push(error.to_string()),
                    }
                }
            }
        }
        problems
    }

    fn item(&self, place: &Place) -> Option<&Item> {
        let mut table = self.document.as_item();
        for name in &place.tables {
            table = table.get(name)?;
        }
        table.get(place.name)
    }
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
        Kind::Choice(_) | Kind::TimeZone => Some(Value::Text(text.to_string().into())),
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
            _ => false,
        };
        if fits { Ok(()) } else { Err(format!("{} should be {}", self.key, self.kind).into()) }
    }

    fn read(&self, item: &Item) -> Option<Value> {
        let value = match self.kind {
            Kind::Switch => Value::Switch(item.as_bool()?),
            Kind::Number { .. } => Value::Number(item.as_float().or(item.as_integer().map(|n| n as f64))?),
            Kind::Choice(_) | Kind::TimeZone => Value::Text(item.as_str()?.to_string().into()),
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
        Config { path: "/nonexistent/config.toml".into(), document: text.parse().unwrap() }
    }

    #[test]
    fn every_default_is_allowed() {
        for setting in SETTINGS.iter().chain(APP_SETTINGS) {
            setting.check(&setting.default).unwrap();
        }
    }

    #[test]
    fn unusable_values_become_the_default() {
        let config = config("[appearance]\ndark_mode = \"pink\"\ntext_size = 2\n[devices]\ncamera = \"no\"\nx = 1\n");
        assert_eq!(config.get("appearance.dark_mode").unwrap(), Value::Text("desktop".into()));
        assert_eq!(config.get("appearance.text_size").unwrap(), Value::Number(2.0));
        assert!(config.is_on("devices.camera"));
        assert!(config.get("devices.x").is_err());
        assert_eq!(config.problems().len(), 3, "{:?}", config.problems());
    }

    #[test]
    fn keeps_what_the_user_wrote() {
        let folder = std::env::temp_dir().join(format!("apklander-config-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join(FILE_NAME);
        fs::write(&path, "# Mine\n[devices]\ncamera = true # for calls\n").unwrap();
        let mut config = Config::load(path.clone()).unwrap();
        config.set("devices.camera", &Value::Switch(false)).unwrap();
        config.set("apps.org.example.chat.internet", &Value::Switch(false)).unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "# Mine\n[devices]\ncamera = false # for calls\n\n[apps.\"org.example.chat\"]\ninternet = false\n"
        );
        let config = Config::load(path).unwrap();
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
