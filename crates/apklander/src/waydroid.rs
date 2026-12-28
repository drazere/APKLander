// SPDX-License-Identifier: GPL-3.0-or-later
//! Talking to Waydroid itself.

use std::{collections::HashMap, path::PathBuf};

use crate::Result;

/// Where the bridge listens. Android's `/data` is a normal folder on the host.
pub fn bridge_socket() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("APKLANDER_BRIDGE") {
        return Ok(path.into());
    }
    Ok(data_home()?.join("waydroid/data/local/tmp/apklander/bridge.sock"))
}

/// The folder for the user's application data.
pub fn data_home() -> Result<PathBuf> {
    Ok(std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::home_dir().map(|home| home.join(".local/share")))
        .ok_or("can't find the home folder")?)
}

/// Waydroid freezes Android while none of its own windows are open. Does nothing if Android is running.
pub fn unfreeze() -> Result<()> {
    call("Unfreeze").map(drop)
}

pub fn freeze() -> Result<()> {
    call("Freeze").map(drop)
}

pub fn is_frozen() -> Result<bool> {
    let session: HashMap<String, String> = call("GetSession")?.body().deserialize()?;
    Ok(session.get("state").is_some_and(|state| state == "FROZEN"))
}

fn call(method: &str) -> Result<zbus::Message> {
    let interface = Some("id.waydro.ContainerManager");
    zbus::blocking::Connection::system()?
        .call_method(Some("id.waydro.Container"), "/ContainerManager", interface, method, &())
        .map_err(|e| format!("can't reach Waydroid: {e}").into())
}
