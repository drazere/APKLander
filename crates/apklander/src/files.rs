// SPDX-License-Identifier: GPL-3.0-or-later
//! Writing files safely, and files that only exist in memory.

use std::{
    fs::{self, File},
    io::{self, Seek, Write},
    os::{
        fd::OwnedFd,
        unix::fs::{FileExt, PermissionsExt},
    },
    path::Path,
};

use rustix::fs::{MemfdFlags, memfd_create};

use crate::Result;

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

/// Makes a file that can be given to another program.
pub fn in_memory(contents: &[u8]) -> io::Result<OwnedFd> {
    let mut file = File::from(memfd_create("apklander", MemfdFlags::CLOEXEC)?);
    file.write_all(contents)?;
    file.rewind()?;
    Ok(file.into())
}

/// Reads a file from another program.
pub fn read_small(file: OwnedFd, limit: u64) -> Result<Vec<u8>> {
    let file = File::from(file);
    let info = file.metadata()?;
    // Reading anything else, such as a pipe, could wait forever.
    if !info.is_file() || info.len() > limit {
        return Err("it isn't a small file".into());
    }
    let mut contents = vec![0; info.len() as usize];
    file.read_exact_at(&mut contents, 0)?;
    Ok(contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_files_from_memory() {
        let file = in_memory(b"text").unwrap();
        assert_eq!(read_small(file.try_clone().unwrap(), 4).unwrap(), b"text");
        assert!(read_small(file, 3).is_err());
        assert!(read_small(File::open("/dev/null").unwrap().into(), 3).is_err());
    }
}
