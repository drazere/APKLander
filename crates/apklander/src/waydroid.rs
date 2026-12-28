// SPDX-License-Identifier: GPL-3.0-or-later
//! Talking to Waydroid itself.

use std::path::PathBuf;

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
    zbus::blocking::Connection::system()?
        .call_method(
            Some("id.waydro.Container"),
            "/ContainerManager",
            Some("id.waydro.ContainerManager"),
            "Unfreeze",
            &(),
        )
        .map_err(|e| format!("can't reach Waydroid: {e}"))?;
    Ok(())
}
