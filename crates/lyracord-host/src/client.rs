//! Whether this process is the client that Lyracord manages.

use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::fs::MetadataExt;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

#[cfg(target_os = "macos")]
use lyracord_core::copy::{APP, CopyRecord, PROGRAM};
use lyracord_core::paths::Paths;
#[cfg(target_os = "linux")]
use lyracord_phoenix::{Platform, Selection};

#[cfg(target_os = "macos")]
use crate::macos;

/// A managed build, as it is recorded in the store.
#[derive(Clone, Debug)]
pub(crate) struct Client {
    pub version: String,
    /// Of the official package, in hexadecimal digits.
    pub package: String,
    /// The folder with everything of this build.
    #[cfg(target_os = "linux")]
    pub folder: PathBuf,
}

/// The build this process runs, when it is one that the store uses. Decided by the real path and the
/// file itself, never by a name. Only reads, and in another program not more than two paths.
#[cfg(target_os = "linux")]
pub(crate) fn managed(paths: &Paths) -> Option<Client> {
    let store = fs::canonicalize(paths.phoenix()).ok()?;
    // This is the real path as the kernel has it, whatever the program was called by.
    let program = std::env::current_exe().ok()?;
    if !program.starts_with(&store) {
        return None;
    }
    // This link leads to the running file even when another one is at its path now.
    let running = fs::metadata("/proc/self/exe").ok()?;
    let selection = Selection::read(&store, Platform::LinuxX64).ok()?;
    let build = [selection.current, selection.previous]
        .into_iter()
        .flatten()
        .find(|build| {
            let stored = build.main_binary();
            fs::canonicalize(&stored).is_ok_and(|stored| stored == program)
                && fs::metadata(&stored)
                    .is_ok_and(|file| (file.dev(), file.ino()) == (running.dev(), running.ino()))
        })?;
    Some(Client {
        version: build.version().to_string(),
        package: build.package_sha256().to_string(),
        folder: fs::canonicalize(build.folder()).ok()?,
    })
}

/// The build whose copy this process runs, when it is the copy that the launcher made. Decided by the place from which
/// the kernel loaded the program and by the hash of its code, never by a name. In another program it only asks for
/// two paths.
#[cfg(target_os = "macos")]
pub(crate) fn managed(paths: &Paths) -> Option<Client> {
    let folder = fs::canonicalize(paths.copy()).ok()?;
    if macos::program()? != folder.join(APP).join(PROGRAM) {
        return None;
    }
    let record = CopyRecord::read(&folder)?;
    (macos::code()? == record.code).then_some(Client {
        version: record.version,
        package: record.package,
    })
}
