// SPDX-License-Identifier: GPL-3.0-or-later
//! What the desktop and this computer are set to, for settings that follow them.

use std::{
    fs,
    path::{Path, PathBuf},
};

use zbus::{
    blocking::{Connection, Proxy},
    zvariant::{OwnedValue, Value},
};

const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";
const DARK: u32 = 1;

fn settings_portal() -> zbus::Result<Proxy<'static>> {
    Proxy::new(
        &Connection::session()?,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Settings",
    )
}

fn read_dark(portal: &Proxy) -> zbus::Result<bool> {
    // Desktops with an older portal only have the second one, which wraps the value once more.
    let value: OwnedValue = portal
        .call("ReadOne", &(NAMESPACE, KEY))
        .or_else(|_: zbus::Error| portal.call("Read", &(NAMESPACE, KEY)))?;
    Ok(number(&value) == Some(DARK))
}

fn number(value: &Value) -> Option<u32> {
    match value {
        Value::Value(inner) => number(inner),
        Value::U32(number) => Some(*number),
        _ => None,
    }
}

/// Reports whether the desktop asks apps to be dark, now and whenever that changes. Desktops that don't say are
/// treated as light. Runs in another thread, because the portal can take many seconds to start.
pub fn watch_dark(report: impl Fn(bool) + Send + 'static) {
    std::thread::spawn(move || {
        let watch = || -> zbus::Result<()> {
            let portal = settings_portal()?;
            // Before reading, so that no change is missed in between.
            let changes = portal.receive_signal("SettingChanged")?;
            report(read_dark(&portal).unwrap_or(false));
            for change in changes {
                let body = change.body();
                let (namespace, key, value) = body.deserialize::<(&str, &str, Value)>()?;
                if (namespace, key) == (NAMESPACE, KEY) {
                    report(number(&value) == Some(DARK));
                }
            }
            Ok(())
        };
        if watch().is_err() {
            report(false);
        }
    });
}

/// This computer's time zone, for example "Europe/Berlin".
pub fn time_zone() -> String {
    let link = fs::read_link("/etc/localtime").ok().and_then(|link| zone_of(&link));
    link.or_else(|| Some(fs::read_to_string("/etc/timezone").ok()?.trim().to_string()))
        .filter(|zone| !zone.is_empty())
        .unwrap_or_else(|| "UTC".into())
}

fn zone_of(link: &Path) -> Option<String> {
    Some(link.to_str()?.split_once("zoneinfo/")?.1.to_string())
}

/// Whether this computer runs on its battery.
pub fn on_battery() -> bool {
    is_on_battery(Path::new("/sys/class/power_supply"))
}

fn is_on_battery(supplies: &Path) -> bool {
    let supplies: Vec<PathBuf> =
        fs::read_dir(supplies).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
    let is = |supply: &PathBuf, file, text| {
        fs::read_to_string(supply.join(file)).is_ok_and(|content| content.trim() == text)
    };
    // Mice and the like have batteries too.
    let is_empty_soon = |supply| {
        is(supply, "type", "Battery") && is(supply, "status", "Discharging") && !is(supply, "scope", "Device")
    };
    let is_plugged_in = |supply| is(supply, "type", "Mains") && is(supply, "online", "1");
    supplies.iter().any(is_empty_soon) && !supplies.iter().any(is_plugged_in)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_when_the_battery_is_used() {
        let folder = std::env::temp_dir().join(format!("apklander-power-{}", std::process::id()));
        let set = |supply: &str, files: &[(&str, &str)]| {
            fs::create_dir_all(folder.join(supply)).unwrap();
            files.iter().for_each(|(name, text)| fs::write(folder.join(supply).join(name), text).unwrap());
        };
        assert!(!is_on_battery(&folder));
        set("mouse", &[("type", "Battery\n"), ("scope", "Device\n"), ("status", "Discharging\n")]);
        assert!(!is_on_battery(&folder));
        set("BAT0", &[("type", "Battery\n"), ("scope", "System\n"), ("status", "Discharging\n")]);
        set("AC", &[("type", "Mains\n"), ("online", "0\n")]);
        assert!(is_on_battery(&folder));
        // Some computers use both at once when they are busy.
        set("AC", &[("online", "1\n")]);
        assert!(!is_on_battery(&folder));
        set("AC", &[("online", "0\n")]);
        set("BAT0", &[("status", "Full\n")]);
        assert!(!is_on_battery(&folder));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn finds_the_time_zone() {
        assert_eq!(zone_of(Path::new("../usr/share/zoneinfo/Europe/Berlin")).unwrap(), "Europe/Berlin");
        assert_eq!(zone_of(Path::new("/etc/zoneinfo/UTC")).unwrap(), "UTC");
        assert_eq!(zone_of(Path::new("/somewhere/else")), None);
    }

    #[test]
    fn unwraps_the_old_portal_value() {
        let nested = Value::Value(Box::new(Value::Value(Box::new(Value::U32(1)))));
        assert_eq!(number(&nested), Some(1));
        assert_eq!(number(&Value::from("1")), None);
    }
}
