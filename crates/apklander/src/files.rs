// SPDX-License-Identifier: GPL-3.0-or-later
//! Writing files safely.

use std::{fs, io, os::unix::fs::PermissionsExt, path::Path};

/// Replaces the file in one step, so that nobody sees half of it.
pub fn replace(path: &Path, contents: &[u8]) -> io::Result<()> {
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".new");
    fs::write(&temporary, contents)?;
    fs::set_permissions(&temporary, fs::Permissions::from_mode(0o644))?;
    fs::rename(&temporary, path)
}

/// Like `replace`, but leaves a file alone that is already right, because others may watch it for changes.
pub fn replace_if_changed(path: &Path, contents: &[u8]) -> io::Result<()> {
    if fs::read(path).is_ok_and(|old| old == contents) { Ok(()) } else { replace(path, contents) }
}
