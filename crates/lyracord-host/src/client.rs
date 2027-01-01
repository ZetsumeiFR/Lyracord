//! Whether this process is the client that Lyracord manages.

use std::fs;
use std::os::unix::fs::MetadataExt;
#[cfg(target_os = "linux")]
use std::path::PathBuf;

use lyracord_core::paths::Paths;
use lyracord_phoenix::{Platform, Selection};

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

const PLATFORM: Platform = if cfg!(target_os = "macos") {
    Platform::MacosArm64
} else {
    Platform::LinuxX64
};

/// The build this process runs, when it is one that the store uses. Decided by the real path and the
/// file itself, never by a name. Only reads, and in another program not more than two paths.
pub(crate) fn managed(paths: &Paths) -> Option<Client> {
    let store = fs::canonicalize(paths.phoenix()).ok()?;
    // On Linux this is the real path as the kernel has it, whatever the program was called by.
    let program = std::env::current_exe().ok()?;
    if !program.starts_with(&store) {
        return None;
    }
    // On Linux this link leads to the running file even when another one is at its path now.
    let running = fs::metadata("/proc/self/exe")
        .or_else(|_| fs::metadata(&program))
        .ok()?;
    let selection = Selection::read(&store, PLATFORM).ok()?;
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
        #[cfg(target_os = "linux")]
        folder: fs::canonicalize(build.folder()).ok()?,
    })
}
