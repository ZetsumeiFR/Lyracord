//! `lyracord launch`: starts the stored build of the client with Lyracord, or without.
//!
//! No file of the client is changed. The library is named in `LD_PRELOAD` of the client, and the client's
//! data goes to a folder of Lyracord's. This process stays until the client has ended, because only a
//! parent learns whether a program crashed or was killed; see `lyracord_core::recovery`. A client that
//! starts itself again is followed.
//!
//! One launcher at a time starts the client, and holds a lock for as long as that client runs. So two starts
//! at once cannot leave the window of the one without Lyracord: the second hands over to the client, or
//! says that it is still starting.

mod library;
mod notify;
mod prepare;
mod regular;
#[cfg_attr(not(target_os = "linux"), path = "no_sign_in.rs")]
mod sign_in;
mod slow;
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
use std::process::{Command, ExitCode};
use std::time::{Duration, SystemTime};

use lyracord_core::paths::{Paths, PathsError};
use lyracord_core::recovery::{RecoveryFile, Versions, boot_id};
use lyracord_core::session;
use lyracord_phoenix::{Build, Platform, Store};
use thiserror::Error;

use crate::report;
use library::Preload;
use sign_in::{Missing, SignIn};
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
    #[error("Lyracord cannot start Discord on this system yet")]
    Unsupported,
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
    #[error("Discord did not start")]
    Start(#[source] io::Error),
}

pub fn execute(arguments: &Arguments) -> ExitCode {
    match launch(arguments) {
        Ok(code) => ExitCode::from(code),
        Err(failure) => {
            report(&failure);
            notify::show_last("Discord was not started", &format!("{failure}."));
            ExitCode::from(NOT_STARTED)
        }
    }
}

fn launch(arguments: &Arguments) -> Result<u8, Failure> {
    if !cfg!(target_os = "linux") {
        return Err(Failure::Unsupported);
    }
    let paths = Paths::from_env()?;
    let variable = |name: &str| {
        let value = std::env::var_os(name);
        // Without `HOME` the system knows the folder.
        value.or_else(|| {
            std::env::home_dir()
                .filter(|_| name == "HOME")
                .map(Into::into)
        })
    };
    let regular = regular::profile(variable, &paths.client_data());
    // See the table in `sign_in`.
    let mut sign_in = SignIn::start(&paths);
    if let Some(folder) = regular
        && let Some(why) = sign_in.missing.take_if(|why| !why.is_safe_beside_regular())
    {
        return Err(Failure::RegularDiscord { folder, why });
    }
    let build = usable_build(&paths, SystemTime::now())?;
    let program = build.main_binary();
    let program = fs::canonicalize(&program).map_err(Failure::Start)?;
    let mode = &arguments.mode;
    let mut preload = Preload::inherited();

    let data = paths.client_data();
    let was_used = fs::read_dir(&data).is_ok_and(|mut entries| entries.next().is_some());
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&data)
        .map_err(|error| Failure::Data(data.clone(), error))?;
    let mut command = Command::new(&program);
    command
        .args(&arguments.arguments)
        .env("LIBDISCORD_DATA_DIR", data);
    session::give_back(&mut command);
    sign_in.give_to(&mut command);

    let lock = match turn::take(&paths)? {
        Turn::Mine(lock) => lock,
        Turn::Theirs(_) if mode.recovery || mode.normal || mode.vanilla => {
            return Err(Failure::Running);
        }
        Turn::Theirs(age) if age < READY => return Err(Failure::Starting),
        Turn::Theirs(_) => {
            eprintln!("note: Discord is already running and gets this start");
            // Should that client be ending just now, this one stays, so it gets the library too.
            match library::find() {
                Ok(library) => preload.add(library),
                Err(reason) => eprintln!("note: {}: {reason}", prepare::CANNOT_USE),
            }
            preload.give_to(&mut command);
            let client = supervise::start(command).map_err(Failure::Start)?;
            return Ok(client.wait().map_err(Failure::Start)?.code());
        }
    };
    sign_in.explain_once(&paths, was_used);
    // Nothing of Lyracord's may be needed to start the client alone, so nothing is looked for before it is
    // known that it is wanted, and whatever goes wrong with it leaves the client alone.
    let versions = Versions::new(&build.version(), &build.package_sha256());
    let library = if mode.vanilla || !prepare::wants_library(&paths, &versions, mode) {
        None
    } else {
        prepare::usable_library()
    };
    let uses_library = library.is_some();
    if let Some(library) = library {
        prepare::tell_about_settings(&paths);
        // Without it the library searches itself, which the start of the client then waits for.
        if let Err(error) = warm::fill_cache(&build, &paths.site_cache()) {
            eprintln!("note: the search for the sites was not prepared: {error}");
        }
        preload.add(library);
    }
    preload.give_to(&mut command);
    let name = |pid| {
        if let Some(Err(error)) = lock.as_ref().map(|lock| lock.name_client(pid)) {
            // Others then wait for a while and give up.
            eprintln!("note: other starts will not find this one: {error}");
        }
    };
    let mut client = supervise::start(command).map_err(Failure::Start)?;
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
    let selection = Store::new(&folder).selection(Platform::LinuxX64)?;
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
