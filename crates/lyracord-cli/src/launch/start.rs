//! How the client starts on Linux: the stored build itself, as a child of this process.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use lyracord_core::paths::Paths;
use lyracord_core::session;
use lyracord_phoenix::{Build, Platform};

use super::library::{LIBRARY, PRELOAD};
use super::sign_in::SignIn;
use super::supervise::{self, Client};
use super::{Failure, regular};

pub const PLATFORM: Platform = Platform::LinuxX64;

/// Where the programs of managed clients are.
pub fn folder(paths: &Paths) -> PathBuf {
    paths.phoenix()
}

/// Only asked about clients that the library does not know. Here nothing of theirs is replaced, and the second client
/// hands over by itself.
pub fn is_running(_: &Paths) -> bool {
    false
}

pub struct Starter {
    sign_in: SignIn,
}

impl Starter {
    pub fn new(paths: &Paths) -> Result<Self, Failure> {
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
        let mut sign_in = SignIn::start(paths);
        if let Some(folder) = regular
            && let Some(why) = sign_in.missing.take_if(|why| !why.is_safe_beside_regular())
        {
            return Err(Failure::RegularDiscord { folder, why });
        }
        Ok(Self { sign_in })
    }

    pub fn explain_once(&self, paths: &Paths, was_used: bool) {
        self.sign_in.explain_once(paths, was_used);
    }

    /// Starts the client, and returns its program too. `library` is for a client that gets Lyracord.
    pub fn start(
        &self,
        paths: &Paths,
        build: &Build,
        arguments: &[OsString],
        library: Option<&Path>,
    ) -> Result<(PathBuf, Client), Failure> {
        let program = fs::canonicalize(build.main_binary()).map_err(Failure::Start)?;
        let mut command = Command::new(&program);
        command
            .args(arguments)
            .env("LIBDISCORD_DATA_DIR", paths.client_data());
        session::give_back(&mut command);
        self.sign_in.give_to(&mut command);
        let mut preload = Preload::inherited();
        if let Some(library) = library {
            preload.add(library.to_owned());
        }
        preload.give_to(&mut command);
        let client = supervise::start(command).map_err(Failure::Start)?;
        Ok((program, client))
    }

    /// Hands the arguments over to the client that runs, and returns the exit code. Should that one be ending just now,
    /// this one stays.
    pub fn start_again(
        &self,
        paths: &Paths,
        build: &Build,
        arguments: &[OsString],
        library: Option<&Path>,
    ) -> Result<u8, Failure> {
        let (_, client) = self.start(paths, build, arguments, library)?;
        Ok(client.wait().map_err(Failure::Start)?.code())
    }
}

/// What the client loads before its own code.
pub struct Preload {
    library: Option<PathBuf>,
    others: Option<OsString>,
}

impl Preload {
    /// What the user loads into every program. Started from a program that the client has opened, this
    /// process has a library of Lyracord in its own list; the client gets that only from [`add`](Self::add).
    pub fn inherited() -> Self {
        let list = std::env::var_os(PRELOAD).unwrap_or_default();
        Self::new(&list)
    }

    pub(super) fn new(list: &OsStr) -> Self {
        // The system's loader splits at both.
        let entries = list.as_bytes().split(|byte| matches!(byte, b':' | b' '));
        let is_other = |entry: &&[u8]| {
            let name = Path::new(OsStr::from_bytes(entry)).file_name();
            !entry.is_empty() && name != Some(OsStr::new(LIBRARY))
        };
        let others: Vec<_> = entries.filter(is_other).collect();
        Self {
            library: None,
            others: (!others.is_empty()).then(|| OsString::from_vec(others.join(&b':'))),
        }
    }

    pub fn add(&mut self, library: PathBuf) {
        self.library = Some(library);
    }

    /// Lyracord's library first.
    pub(super) fn list(&self) -> Option<OsString> {
        let library = self.library.as_deref().map(Path::as_os_str);
        let entries: Vec<_> = library.into_iter().chain(self.others.as_deref()).collect();
        (!entries.is_empty()).then(|| entries.join(OsStr::new(":")))
    }

    pub fn give_to(&self, command: &mut Command) {
        match self.list() {
            Some(list) => command.env(PRELOAD, list),
            None => command.env_remove(PRELOAD),
        };
    }
}
