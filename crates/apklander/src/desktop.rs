// SPDX-License-Identifier: GPL-3.0-or-later
//! What the desktop and this computer are set to, for settings that follow them.

use std::{fs, path::Path};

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

#[cfg(test)]
mod tests {
    use super::*;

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
