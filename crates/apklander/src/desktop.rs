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

/// Whether the desktop asks apps to be dark. Desktops that don't say are treated as light.
pub fn is_dark() -> bool {
    let read = || -> zbus::Result<bool> {
        let portal = settings_portal()?;
        // Desktops with an older portal only have the second one, which wraps the value once more.
        let value: OwnedValue = portal
            .call("ReadOne", &(NAMESPACE, KEY))
            .or_else(|_: zbus::Error| portal.call("Read", &(NAMESPACE, KEY)))?;
        Ok(number(&value) == Some(DARK))
    };
    read().unwrap_or(false)
}

fn number(value: &Value) -> Option<u32> {
    match value {
        Value::Value(inner) => number(inner),
        Value::U32(number) => Some(*number),
        _ => None,
    }
}

/// Calls back from another thread whenever the desktop switches between light and dark.
pub fn on_dark_changed(callback: impl Fn() + Send + 'static) {
    std::thread::spawn(move || {
        // Without a portal nothing ever changes.
        let Ok(changes) = settings_portal().and_then(|portal| portal.receive_signal("SettingChanged")) else {
            return;
        };
        for change in changes {
            let body = change.body();
            if let Ok((namespace, key, _)) = body.deserialize::<(&str, &str, Value)>()
                && (namespace, key) == (NAMESPACE, KEY)
            {
                callback();
            }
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
