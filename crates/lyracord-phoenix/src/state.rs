//! Which folders the store announced, and which builds are in use.
//!
//! `state.json` is only ever replaced as a whole, by a rename. It decides which builds are used
//! and which are no longer needed. It gives no permission to delete: see `ownership`.

use std::fs::{self, File};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::Digest;

use crate::ownership::{self, exists, free_path};
use crate::recovery::Recovery;
use crate::{Error, Platform, Sha256, Version, checkpoint};

const FILE: &str = "state.json";
const FORMAT: &str = "lyracord-phoenix-state-2";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct State {
    /// The build of the last successful fetch.
    pub current: Option<String>,
    /// The build that was current before, of another version.
    pub previous: Option<String>,
    pub folders: Vec<Folder>,
    /// Set from a recovery until a fetch has reported it. Nothing is deleted in the meantime.
    pub recovery: Option<Recovery>,
}

/// The state as it is written.
#[derive(Debug, Serialize, Deserialize)]
struct StateFile {
    format: String,
    /// The name this file was written under, before it was renamed.
    file: String,
    /// Over the state, to notice a change by anyone else.
    sha256: Sha256,
    #[serde(flatten)]
    state: State,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Folder {
    pub name: String,
    pub status: Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Status {
    /// About to be created. If something is in it, someone else put it there.
    Claimed,
    /// Being filled.
    Incomplete,
    Complete,
    /// Being reduced to its main binary.
    Retiring,
    /// An older build of which only the main binary is kept. This is final.
    MainBinary,
    /// Being removed.
    Removing,
}

/// The part of the store that belongs to one platform.
#[derive(Debug, Clone)]
pub(crate) struct Shelf {
    pub platform: Platform,
    pub folder: PathBuf,
}

impl State {
    pub fn is_selected(&self, name: &str) -> bool {
        [&self.current, &self.previous].contains(&&Some(name.to_owned()))
    }

    pub fn status(&self, name: &str) -> Option<Status> {
        let mut folders = self.folders.iter();
        let folder = folders.find(|folder| folder.name == name)?;
        Some(folder.status)
    }

    pub fn set_status(&mut self, name: &str, status: Status) {
        for folder in &mut self.folders {
            if folder.name == name {
                folder.status = status;
            }
        }
    }

    fn sha256(&self) -> serde_json::Result<Sha256> {
        let digest = sha2::Sha256::digest(serde_json::to_vec(self)?);
        Ok(Sha256::from(<[u8; 32]>::from(digest)))
    }
}

impl StateFile {
    /// Refuses anything but the unchanged contents of a state file.
    fn parse(bytes: &[u8]) -> Option<Self> {
        let file: Self = serde_json::from_slice(bytes).ok()?;
        let unchanged = file.sha256 == file.state.sha256().ok()?;
        (file.format == FORMAT && unchanged).then_some(file)
    }
}

impl Shelf {
    /// Held until the returned file is dropped or the process ends.
    pub fn lock(&self) -> Result<File, Error> {
        let path = self.folder.join("lock");
        let file = ownership::open_lock(&path)?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(fs::TryLockError::WouldBlock) => Err(Error::Busy(self.folder.clone())),
            Err(fs::TryLockError::Error(source)) => Err(Error::Io { path, source }),
        }
    }

    /// Reads the state, or works it out from the builds when the file is of no use. Changes nothing
    /// on disk.
    pub fn load(&self) -> Result<State, Error> {
        if let Some((state, _)) = self.read_file()? {
            return Ok(state);
        }
        let missing = !exists(&self.folder.join(FILE));
        let mut state = self.scan()?;
        // Without a file and without builds this is simply a new store.
        let is_new = missing
            && state
                .recovery
                .as_ref()
                .is_none_or(|recovery| recovery.found == 0);
        if is_new {
            state.recovery = None;
        }
        Ok(state)
    }

    /// Nothing when there is no state file that this version understands.
    fn read_file(&self) -> Result<Option<(State, Vec<u8>)>, Error> {
        let path = self.folder.join(FILE);
        // A pipe, for example, would block.
        if !fs::symlink_metadata(&path).is_ok_and(|found| found.is_file()) {
            return Ok(None);
        }
        let bytes = fs::read(&path).map_err(Error::at(&path))?;
        Ok(StateFile::parse(&bytes).map(|file| (file.state, bytes)))
    }

    /// Replaces the state in one step, and remembers in `known` what is on disk now. Returns the
    /// new path of a file that someone else had put there.
    pub fn save(
        &self,
        state: &State,
        known: &mut Option<Vec<u8>>,
    ) -> Result<Option<PathBuf>, Error> {
        let name = format!("{FILE}.{:016x}", RandomState::new().hash_one(FILE));
        let temporary = self.folder.join(&name);
        let write = || {
            let bytes = serde_json::to_vec_pretty(&StateFile {
                format: FORMAT.to_owned(),
                file: name,
                sha256: state.sha256()?,
                state: state.clone(),
            })?;
            let mut file = File::create_new(&temporary)?;
            checkpoint::reached();
            // In one call, so that a kill leaves either nothing or everything.
            file.write_all(&bytes)?;
            checkpoint::reached();
            checkpoint::sync(&file)?;
            Ok(bytes)
        };
        let bytes = write().map_err(Error::at(&temporary))?;
        checkpoint::reached();
        let path = self.folder.join(FILE);
        let aside = ownership::replace_state(&temporary, &path, known.as_deref())?;
        *known = Some(bytes);
        self.sync()?;
        Ok(aside)
    }

    /// Loads the state and makes sure that it is on disk, as described by the second value. A file
    /// that is of no use is renamed.
    pub fn load_or_recover(&self) -> Result<(State, Option<Vec<u8>>), Error> {
        if let Some((state, bytes)) = self.read_file()? {
            return Ok((state, Some(bytes)));
        }
        let mut state = self.load()?;
        let mut known = None;
        if let Some(recovery) = &mut state.recovery {
            recovery.set_aside = ownership::set_aside(&self.folder.join(FILE))?;
            self.save(&state, &mut known)?;
        }
        Ok((state, known))
    }

    /// Removes state files that a killed process had not put in place. Each one holds its own name.
    pub fn remove_unfinished_states(&self) -> Result<(), Error> {
        for path in entries_of(&self.folder)? {
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let nonce = name
                .strip_prefix(FILE)
                .and_then(|name| name.strip_prefix('.'));
            let hexadecimal = |byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
            if nonce.is_some_and(|nonce| nonce.len() == 16 && nonce.bytes().all(hexadecimal)) {
                let is_own =
                    |bytes: &[u8]| StateFile::parse(bytes).is_some_and(|it| it.file == name);
                ownership::remove_unfinished_state(&path, is_own)?;
            }
        }
        Ok(())
    }

    /// Makes a rename in this folder survive a power failure.
    fn sync(&self) -> Result<(), Error> {
        File::open(&self.folder)
            .and_then(|folder| checkpoint::sync(&folder))
            .map_err(Error::at(&self.folder))
    }

    /// A name for a new build folder that nothing has yet.
    pub fn free_name(&self, version: Version, digest: &str) -> String {
        let path = free_path(&self.folder.join(format!("{version}-{}", &digest[..12])));
        let name = path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }
}

/// The paths in `folder`, which may not exist.
pub(crate) fn entries_of(folder: &Path) -> Result<Vec<PathBuf>, Error> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries.map_err(Error::at(folder))?,
    };
    entries
        .map(|entry| Ok(entry.map_err(Error::at(folder))?.path()))
        .collect()
}
