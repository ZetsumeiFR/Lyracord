//! Links in a folder that only the user can open.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, symlink};
use std::path::Path;

/// Makes the folder if needed. One that is there and not private is refused and not repaired: others may have put
/// something into it.
pub fn private_folder(folder: &Path) -> io::Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let found = fs::symlink_metadata(folder)?;
    let is_own = found.uid() == rustix::process::geteuid().as_raw();
    if found.is_dir() && is_own && found.mode() & 0o077 == 0 {
        Ok(())
    } else {
        let problem = format!("{} is not a private folder of this user", folder.display());
        Err(io::Error::new(io::ErrorKind::PermissionDenied, problem))
    }
}

/// Lets `link` lead to `target`.
pub fn link(target: &Path, link: &Path) -> io::Result<()> {
    if fs::read_link(link).is_ok_and(|known| known == target) {
        return Ok(());
    }
    // In one step, because a running client may be using the old one, and another launch may do the same.
    let mut unfinished = link.as_os_str().to_owned();
    unfinished.push(format!(".{}", std::process::id()));
    remove(Path::new(&unfinished))?;
    symlink(target, &unfinished)?;
    fs::rename(&unfinished, link)
}

pub fn remove(link: &Path) -> io::Result<()> {
    match fs::remove_file(link) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        Ok(()) | Err(_) => Ok(()),
    }
}
