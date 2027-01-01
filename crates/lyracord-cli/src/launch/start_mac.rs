//! How the client starts on macOS: as a copy of the stored build, by macOS itself.
//!
//! The guard in the copy keeps its sign-in and its data apart from a regular Discord in every start, so there is nothing
//! to look for and nothing to refuse here. Whether the copy loads Lyracord's library is said by a link beside it, so a
//! client that starts itself again, or from the Dock, does what the last launch decided.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use lyracord_core::copy::{APP, PROGRAM};
use lyracord_core::paths::Paths;
use lyracord_guard::TASK;
use lyracord_macos::{Apple, Copies, DISCORD, Original, Source, running};
use lyracord_phoenix::{Build, Platform};

use super::supervise::{self, Client};
use super::{Failure, library, notify};

pub const PLATFORM: Platform = Platform::MacosArm64;
const GUARD: &str = "liblyracordguard.dylib";

/// Where the programs of managed clients are.
pub fn folder(paths: &Paths) -> PathBuf {
    paths.copy()
}

/// Whether a client runs from the copy, however it was started. Its copy must stay as it is.
pub fn is_running(paths: &Paths) -> bool {
    // A client whose copy was deleted under it is not seen: the kernel then no longer says where its program was.
    fs::canonicalize(&paths.data).is_ok_and(|data| {
        let real = Paths {
            config: data.clone(),
            data,
        };
        !running(&real.copy().join(APP).join(PROGRAM)).is_empty()
    })
}

pub struct Starter;

impl Starter {
    #[allow(
        clippy::unnecessary_wraps,
        reason = "on Linux there is something to refuse"
    )]
    pub fn new(_: &Paths) -> Result<Self, Failure> {
        Ok(Self)
    }

    /// Starts the client, and returns its program too. `library` is for a client that gets Lyracord. Only called while
    /// no client runs: this is when the copy is made.
    pub fn start(
        &self,
        paths: &Paths,
        build: &Build,
        arguments: &[OsString],
        library: Option<&Path>,
    ) -> Result<(PathBuf, Client), Failure> {
        let guard = library::installed(GUARD).ok_or(Failure::Guard(GUARD))?;
        let (app, original) = client(build);
        let copies = Copies {
            paths,
            guard: &guard,
            tools: Apple,
        };
        let copy = copies.ready(&Source {
            app: &app,
            version: build.version().to_string(),
            package: build.package_sha256().to_string(),
            original,
        })?;
        if let Some(reason) = copy.lost_sign_in {
            notify::show(
                "Discord asks you to sign in once more",
                &format!(
                    "This is a new version of Lyracord's copy of Discord, and it did not get the sign-in of the one \
                     before it: {reason}. A regular Discord on this Mac is not affected."
                ),
            );
        }
        link(&paths.copy_library(), library).map_err(Failure::Start)?;
        let client = open(paths, arguments)?;
        let ended = || Failure::Start(io::Error::other("it ended at once"));
        let program = paths.copy().join(APP).join(PROGRAM);
        let program = fs::canonicalize(program).map_err(Failure::Start)?;
        Ok((program, client.ok_or_else(ended)?))
    }

    /// Hands the arguments over to the client that runs, and returns the exit code. `_library` is for Linux, where the
    /// second client could stay.
    pub fn start_again(
        &self,
        paths: &Paths,
        _build: &Build,
        arguments: &[OsString],
        _library: Option<&Path>,
    ) -> Result<u8, Failure> {
        match open(paths, arguments)? {
            Some(client) => Ok(client.wait().map_err(Failure::Start)?.code()),
            // It was done before macOS knew it. That is what such a client is for.
            None => Ok(0),
        }
    }

    #[allow(clippy::unused_self, reason = "on Linux it says what it found")]
    pub fn explain_once(&self, _: &Paths, _: bool) {}
}

/// `None` when the client has ended already.
fn open(paths: &Paths, arguments: &[OsString]) -> Result<Option<Client>, Failure> {
    let app = fs::canonicalize(paths.copy().join(APP)).map_err(Failure::Start)?;
    // A variable of this process, which the client would inherit, must not turn it into something else.
    if std::env::var_os(TASK).is_some() {
        return Err(Failure::Start(io::Error::other(format!("{TASK} is set"))));
    }
    supervise::start(&app, arguments).map_err(Failure::Start)
}

/// Lets the link lead to the library, or takes it away.
fn link(link: &Path, library: Option<&Path>) -> io::Result<()> {
    match fs::remove_file(link) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        Ok(()) | Err(_) => {}
    }
    library.map_or(Ok(()), |library| symlink(library, link))
}

/// The client's bundle, and whose it is.
fn client(build: &Build) -> (PathBuf, Original<'static>) {
    // A test has no build of Discord's, and nothing on a Mac may look like one.
    #[cfg(feature = "qa")]
    if let Some(app) = std::env::var_os("LYRACORD_QA_CLIENT") {
        let original = Original {
            identifier: "dev.lyracord.test.regular",
            name: "Standin",
            signer: None,
        };
        return (app.into(), original);
    }
    // The store keeps the whole bundle, with the program where every bundle has it.
    let program = build.main_binary();
    let app = program.ancestors().nth(3).unwrap_or(&program);
    (app.to_owned(), DISCORD)
}
