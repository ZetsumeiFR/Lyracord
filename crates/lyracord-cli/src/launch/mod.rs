//! `lyracord launch`: starts the stored build of the client with Lyracord, or without.
//!
//! No file of the stored build is changed. On Linux the library is named in `LD_PRELOAD` of the client; on macOS a
//! copy of the build is started, whose guard loads it. The client's data goes to a folder of Lyracord's. This process stays until the client has ended, because the
//! recovery has to know whether it crashed or was killed; see `lyracord_core::recovery`. A client that
//! starts itself again is followed.
//!
//! One launcher at a time starts the client, and holds a lock for as long as that client runs. So two starts
//! at once cannot leave the window of the one without Lyracord: the second hands over to the client, or
//! says that it is still starting.

mod library;
mod notify;
mod prepare;
#[cfg(target_os = "linux")]
mod regular;
#[cfg(target_os = "linux")]
mod sign_in;
mod slow;
#[cfg_attr(target_os = "macos", path = "start_mac.rs")]
mod start;
mod supervise;
#[cfg(test)]
mod tests;
mod turn;
mod warm;

use std::ffi::OsString;
use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, SystemTime};

use lyracord_core::paths::{Paths, PathsError};
use lyracord_core::recovery::{RecoveryFile, Versions, boot_id};
#[cfg(target_os = "macos")]
use lyracord_macos::CopyError;
use lyracord_phoenix::{Build, Store};
use thiserror::Error;

use crate::{explained, report};
#[cfg(target_os = "linux")]
use sign_in::Missing;
use start::{PLATFORM, Starter};
use turn::Turn;

/// What `launch` returns when it did not start the client. Other codes are the client's own.
const NOT_STARTED: u8 = 125;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// After its build. A build is published a little later, so it has expired when this has passed.
const LIFETIME: Duration = Duration::from_secs(14 * 24 * 60 * 60);

/// How long a client needs at most before it takes what a second start hands over. Its first screen is
/// there after one second.
const READY: Duration = Duration::from_secs(10);

#[derive(clap::Args)]
pub struct Arguments {
    #[command(flatten)]
    mode: Mode,
    /// Handed to Discord, such as a discord:// link
    #[arg(value_name = "ARGUMENT")]
    arguments: Vec<OsString>,
}

#[derive(clap::Args)]
#[group(multiple = false)]
struct Mode {
    /// Start without Lyracord's hooks, until the next version or --normal
    #[arg(long)]
    recovery: bool,
    /// End the recovery and try again everything that was turned off after a crash
    #[arg(long)]
    normal: bool,
    /// Start Discord without Lyracord, this time only
    #[arg(long)]
    vanilla: bool,
}

#[derive(Debug, Error)]
enum Failure {
    #[error(transparent)]
    Paths(#[from] PathsError),
    #[cfg(target_os = "linux")]
    #[error(
        "a regular Discord has its data in {}, or that cannot be ruled out, and both would share one stored \
         sign-in when they use the same account: signing out of one could sign out the other. Lyracord cannot \
         keep them apart here: {why}. If that Discord is no longer in use, move the folder away",
        .folder.display()
    )]
    RegularDiscord { folder: PathBuf, why: Missing },
    #[error("the folder with the Discord builds cannot be read")]
    Store(#[from] lyracord_phoenix::Error),
    #[error("there is no complete Discord build in {}", .0.display())]
    NoBuild(PathBuf),
    #[error(
        "the stored Discord build {version} was published {days} days ago. Discord builds stop working \
         after 14 days, so a newer one is needed"
    )]
    Expired { version: String, days: u64 },
    #[error("cannot create {}", .0.display())]
    Data(PathBuf, #[source] io::Error),
    #[error("Discord is already running; quit it first to start it in another way")]
    Running,
    #[error("Discord is still starting; try again in a few seconds")]
    Starting,
    #[error("another `lyracord launch` is starting or ending Discord; try again in a few seconds")]
    Busy,
    #[cfg(target_os = "macos")]
    #[error(
        "{0} is missing next to the program `lyracord`. Installing Lyracord again repairs that"
    )]
    Guard(&'static str),
    #[cfg(target_os = "macos")]
    #[error("the copy of Discord that Lyracord starts cannot be used")]
    Copy(#[from] CopyError),
    #[error("Discord did not start")]
    Start(#[source] io::Error),
}

pub fn execute(arguments: &Arguments) -> ExitCode {
    match launch(arguments) {
        Ok(code) => ExitCode::from(code),
        Err(failure) => {
            report(&failure);
            notify::show_last(
                "Discord was not started",
                &format!("{}.", explained(&failure)),
            );
            ExitCode::from(NOT_STARTED)
        }
    }
}

fn launch(arguments: &Arguments) -> Result<u8, Failure> {
    let paths = Paths::from_env()?;
    let starter = Starter::new(&paths)?;
    let build = usable_build(&paths, SystemTime::now())?;
    let mode = &arguments.mode;

    let data = paths.client_data();
    let was_used = fs::read_dir(&data).is_ok_and(|mut entries| entries.next().is_some());
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&data)
        .map_err(|error| Failure::Data(data.clone(), error))?;

    let lock = match turn::take(&paths)? {
        Turn::Mine(lock) => lock,
        Turn::Theirs(_) if mode.recovery || mode.normal || mode.vanilla => {
            return Err(Failure::Running);
        }
        Turn::Theirs(age) if age < READY => return Err(Failure::Starting),
        Turn::Theirs(_) => {
            eprintln!("note: Discord is already running and gets this start");
            // Should that client be ending just now, this one stays, so it gets the library too.
            let library = library::find()
                .inspect_err(|reason| eprintln!("note: {}: {reason}", prepare::CANNOT_USE))
                .ok();
            let given = &arguments.arguments;
            let (_, client) = starter.start_again(&paths, &build, given, library.as_deref())?;
            return Ok(client.wait().map_err(Failure::Start)?.code());
        }
    };
    starter.explain_once(&paths, was_used);
    // Nothing of Lyracord's may be needed to start the client alone, so nothing is looked for before it is
    // known that it is wanted, and whatever goes wrong with it leaves the client alone.
    let versions = Versions::new(&build.version(), &build.package_sha256());
    let library = if mode.vanilla || !prepare::wants_library(&paths, &versions, mode) {
        None
    } else {
        prepare::usable_library()
    };
    let uses_library = library.is_some();
    if uses_library {
        prepare::tell_about_settings(&paths);
        // Without it the library searches itself, which the start of the client then waits for.
        if let Err(error) = warm::fill_cache(&build, &paths.site_cache()) {
            eprintln!("note: the search for the sites was not prepared: {error}");
        }
    }
    let name = |pid| {
        if let Some(Err(error)) = lock.as_ref().map(|lock| lock.name_client(pid)) {
            // Others then wait for a while and give up.
            eprintln!("note: other starts will not find this one: {error}");
        }
    };
    let given = &arguments.arguments;
    let (program, mut client) = starter.start(&paths, &build, given, library.as_deref())?;
    loop {
        name(Some(client.pid()));
        let watch = uses_library.then(|| slow::watch(&paths.data, client.pid()));
        let ended = client.wait().map_err(Failure::Start)?;
        drop(watch);
        if uses_library {
            let noted = RecoveryFile::new(&paths.data)
                .change(|state| state.end(ended.pid, ended.end, &boot_id()));
            if let Err(error) = noted {
                eprintln!("note: the end of Discord was not written down: {error}");
            }
        }
        name(None);
        match client.successor(&program) {
            Some(next) => client = next,
            None => return Ok(ended.code()),
        }
    }
}

/// The current build, if the client will not refuse to run because of its age.
fn usable_build(paths: &Paths, now: SystemTime) -> Result<Build, Failure> {
    let folder = paths.phoenix();
    let selection = Store::new(&folder).selection(PLATFORM)?;
    if let Some(notice) = selection.notice {
        eprintln!("note: {notice}");
    }
    let build = selection.current.ok_or(Failure::NoBuild(folder))?;
    match build.time_since_publication(now) {
        Some(age) if age >= LIFETIME => Err(Failure::Expired {
            version: build.version().to_string(),
            days: age.as_secs() / DAY.as_secs(),
        }),
        Some(age) if age >= LIFETIME - DAY => {
            eprintln!("note: this Discord build expires within a day");
            Ok(build)
        }
        Some(_) | None => Ok(build),
    }
}
