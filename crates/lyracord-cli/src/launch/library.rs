//! The library that the client gets, and how.

use std::fs;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use lyracord_build::{MARK, PREFIX};
use lyracord_image::Image;
use thiserror::Error;

use crate::links;

#[cfg(target_os = "linux")]
mod system {
    pub const LIBRARY: &str = "liblyracord.so";
    /// Where the system's loader finds more libraries for a program.
    pub const PRELOAD: &str = "LD_PRELOAD";
    /// It splits the variable at a space and a colon and replaces names after a dollar sign.
    pub const SPECIAL: &[u8] = b" :$";
    pub const NAMES: &str = "a space, a colon or a dollar sign";
}
#[cfg(target_os = "macos")]
mod system {
    pub const LIBRARY: &str = "liblyracord.dylib";
    /// Only for trying the library out. The client gets it from the guard in its copy.
    pub const PRELOAD: &str = "DYLD_INSERT_LIBRARIES";
    pub const SPECIAL: &[u8] = b":";
    pub const NAMES: &str = "a colon";
}
pub use system::{LIBRARY, PRELOAD};
use system::{NAMES, SPECIAL};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How long a program may take to start with the library. It takes a few milliseconds.
const PATIENCE: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(1);

/// Why the client starts without Lyracord.
#[derive(Debug, Error)]
pub enum Unusable {
    #[error("{LIBRARY} is missing next to the program `lyracord`")]
    Missing,
    #[error("the path {} holds {NAMES}, and there is no folder for a link to it", .0.display())]
    Path(PathBuf),
    #[error("no program starts with it: {0}")]
    Refused(String),
    #[error("it did not finish loading within {} seconds", PATIENCE.as_secs())]
    Endless,
    #[error("it does not say to which build of Lyracord it belongs")]
    NoBuild,
    #[error("it belongs to Lyracord {0}, and this is {VERSION}")]
    OtherVersion(String),
    #[error("it belongs to another build of Lyracord {VERSION}")]
    OtherBuild,
}

/// The library of this installation under a path that the client can load it from, tried out: whatever is
/// wrong with it must stop this process and not the client.
pub fn find() -> Result<PathBuf, Unusable> {
    let library = reachable(installed(LIBRARY).ok_or(Unusable::Missing)?)?;
    try_out(&library)?;
    check_build(&library)?;
    Ok(library)
}

/// In `lib` beside the folder of this program, or in the same folder after a build with cargo.
pub fn installed(name: &str) -> Option<PathBuf> {
    let program = std::env::current_exe().and_then(fs::canonicalize).ok()?;
    let folder = program.parent()?;
    [folder.join("../lib").join(name), folder.join(name)]
        .into_iter()
        .find_map(|path| fs::canonicalize(path).ok())
}

/// Whether the variable can hold the path.
fn is_plain(path: &Path) -> bool {
    let is_special = |byte: &u8| SPECIAL.contains(byte);
    !path.as_os_str().as_bytes().iter().any(is_special)
}

/// A path that the variable can hold: the library's own, or a link in the user's runtime folder, which only
/// the user can write to and which the system empties at the logout.
fn reachable(library: PathBuf) -> Result<PathBuf, Unusable> {
    if is_plain(&library) {
        return Ok(library);
    }
    let folder = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute() && is_plain(folder));
    let linked = folder.and_then(|folder| {
        let folder = folder.join("lyracord");
        let link = folder.join(LIBRARY);
        links::private_folder(&folder).ok()?;
        links::link(&library, &link).ok().map(|()| link)
    });
    linked.ok_or(Unusable::Path(library))
}

/// Loads the library into a process that does nothing else. There it returns at once, as in any program but
/// the client.
fn try_out(library: &Path) -> Result<(), Unusable> {
    let refused = |reason: &str| Unusable::Refused(reason.to_owned());
    let failed = |error: io::Error| refused(&error.to_string());
    let program = std::env::current_exe().map_err(failed)?;
    let mut child = Command::new(program)
        .arg("--version")
        .env(PRELOAD, library)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let answer = answer(&mut child);
    if answer.is_none() {
        child.kill().and_then(|()| child.wait()).map_err(failed)?;
    }
    let (is_success, status, errors) = answer.ok_or(Unusable::Endless)?;
    match errors.lines().next() {
        Some(line) => {
            // The system's loader gives its reason in parentheses, after the path that is known here.
            let reason = line.split_once("cannot be preloaded (");
            let reason = reason.and_then(|(_, reason)| reason.split_once(')'));
            Err(refused(reason.map_or(line, |(reason, _)| reason)))
        }
        None if is_success => Ok(()),
        None => Err(refused(&status)),
    }
}

/// Whether the process did well, how it ended and what it said about errors. `None` when it takes too long.
fn answer(child: &mut Child) -> Option<(bool, String, String)> {
    let started = Instant::now();
    let mut errors = child.stderr.take()?;
    let (send, received) = channel();
    // It stays behind when the process has given its output to another one that does not end.
    thread::spawn(move || {
        let mut text = Vec::new();
        // What came before an error is all there is to show.
        let _ = errors.read_to_end(&mut text);
        let _ = send.send(text);
    });
    let errors = received.recv_timeout(PATIENCE).ok()?;
    loop {
        if let Some(status) = child.try_wait().ok()? {
            let errors = String::from_utf8_lossy(&errors).into_owned();
            return Some((status.success(), status.to_string(), errors));
        }
        if started.elapsed() > PATIENCE {
            return None;
        }
        thread::sleep(LOOK_AGAIN);
    }
}

/// This program and the library share files, so they have to agree about them.
fn check_build(library: &Path) -> Result<(), Unusable> {
    let image = Image::open(library).map_err(|error| Unusable::Refused(error.to_string()))?;
    if !image.find(MARK).is_empty() {
        return Ok(());
    }
    let address = *image.find(PREFIX).first().ok_or(Unusable::NoBuild)?;
    // A longer version than this one's is cut off, which still tells them apart.
    let mark = image.bytes(address, MARK.len()).ok_or(Unusable::NoBuild)?;
    let mark = String::from_utf8_lossy(&mark[PREFIX.len()..]);
    let version = mark.split(['+', ';']).next().unwrap_or_default();
    Err(if version == VERSION {
        Unusable::OtherBuild
    } else {
        Unusable::OtherVersion(version.to_owned())
    })
}
