//! Stands in for the programs with which the client opens links and files.
//!
//! The client finds them by name, and they can start a browser that lives longer than the client. The bus
//! address of the client would end under it, and hide the browser's own passwords from it until then. So
//! the client finds links with these names to this program first, which starts the real one in the
//! environment of the user. That works without Lyracord's library too.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitCode};

use lyracord_core::session;

use crate::links;

/// Everything that the client tries, as its program file names it.
const NAMES: [&str; 6] = [
    "xdg-open",
    "gio",
    "gnome-open",
    "kde-open",
    "kde-open5",
    "kde-open6",
];

/// What a shell returns when it cannot start a program.
const NOT_STARTED: u8 = 126;

/// Every Lyracord that one call went through, after the process id, which stays the same from one to the next.
/// Programs that the real one starts later have another.
const PASSED: &str = "LYRACORD_OPENER";

/// Returns the client's `PATH` with the links in the first of the folders that nobody else can change: whoever
/// can, decides what the client starts.
pub fn prepare(folders: impl Iterator<Item = PathBuf>, path: &OsString) -> io::Result<OsString> {
    let mut last = io::ErrorKind::NotFound.into();
    for folder in folders {
        match link_all(&folder, path) {
            Ok(path) => return Ok(path),
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// Puts links to this program into a folder below `folder`. What the system does not have gets no link, so that
/// the client tries the next one.
fn link_all(folder: &Path, path: &OsString) -> io::Result<OsString> {
    let program = env::current_exe().and_then(fs::canonicalize)?;
    let links = folder.join(session::OPENERS);
    links::private_folder(folder)?;
    links::private_folder(&links)?;
    for name in NAMES {
        let link = links.join(name);
        if find(name, path, std::slice::from_ref(&program)).is_some() {
            links::link(&program, &link)?;
        } else {
            links::remove(&link)?;
        }
    }
    let folders = [links].into_iter().chain(env::split_paths(path));
    env::join_paths(folders).map_err(io::Error::other)
}

/// Starts the real program when this one was called by the name of one. Returns only when it was not, or
/// when that failed.
pub fn stand_in() -> Option<ExitCode> {
    let mut arguments = env::args_os();
    let called = PathBuf::from(arguments.next()?);
    let name = called.file_name()?.to_str()?;
    NAMES.contains(&name).then(|| {
        let own = session::users_own(|name| env::var_os(name));
        let path = own.iter().find(|(variable, _)| *variable == "PATH");
        let path = path.map_or_else(|| env::var_os("PATH"), |(_, path)| path.clone());
        // A link or a copy in the user's own `PATH` would otherwise start this one again, and so on for ever.
        let mut passed = passed();
        passed.extend(env::current_exe().and_then(fs::canonicalize));
        let Some(program) = find(name, &path.unwrap_or_default(), &passed) else {
            eprintln!("error: this system has no {name}");
            return ExitCode::from(NOT_STARTED);
        };
        let mut command = Command::new(&program);
        command.arg0(name).args(arguments);
        session::give_back(&mut command);
        if let Ok(passed) = env::join_paths(
            [PathBuf::from(process::id().to_string())]
                .iter()
                .chain(&passed),
        ) {
            command.env(PASSED, passed);
        }
        let error = command.exec();
        eprintln!("error: {} does not start: {error}", program.display());
        ExitCode::from(NOT_STARTED)
    })
}

/// The programs of Lyracord that this call has gone through before this one.
fn passed() -> Vec<PathBuf> {
    let value = env::var_os(PASSED).unwrap_or_default();
    let mut passed = env::split_paths(&value);
    let is_this_call = passed.next() == Some(process::id().to_string().into());
    passed.filter(|_| is_this_call).collect()
}

/// The program that a name means, other than these.
fn find(name: &str, path: &OsString, others: &[PathBuf]) -> Option<PathBuf> {
    env::split_paths(path)
        .map(|folder| folder.join(name))
        .find(|candidate| {
            let is_program = fs::metadata(candidate)
                .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0);
            is_program && fs::canonicalize(candidate).is_ok_and(|real| !others.contains(&real))
        })
}
