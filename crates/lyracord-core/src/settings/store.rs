//! Loading and saving the settings file.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use lyracord_api::SettingError;

use super::document::{ParseError, Settings};
use super::edit::SettingsEdit;
use super::error::{FileProblem, Recovery, SettingsError};
use super::files::{DiskFiles, Files};

const MAIN: &str = "settings.json";
const BACKUP: &str = "settings.backup.json";
const DAMAGED: &str = "settings.damaged.json";
const TEMPORARY: &str = "settings.json.tmp";
/// Separate from the main file, because a rename would replace a locked file.
const LOCK: &str = "settings.lock";

/// A save takes milliseconds. The loader runs inside Discord and must not hang on a stuck one.
const LOCK_WAIT: Duration = Duration::from_secs(2);
const LOCK_RETRY: Duration = Duration::from_millis(10);

/// The right to save. It also ends when the process dies.
pub(super) struct Lock(pub(super) File);

impl Drop for Lock {
    fn drop(&mut self) {
        // Closing alone is not enough: a process that another thread is starting holds a copy
        // of the descriptor for a moment. Should this fail, the lock ends with the last copy.
        drop(self.0.unlock());
    }
}

/// The settings files in one folder.
pub struct SettingsStore {
    folder: PathBuf,
    pub(super) files: Box<dyn Files>,
    pub(super) lock_wait: Duration,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    pub settings: Settings,
    /// Set when the main file could not be used and the backup was.
    pub recovery: Option<Recovery>,
}

/// One state of the settings file on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    file: u64,
    length: u64,
    changed: (i64, i64),
}

/// One settings file as found.
enum Found {
    Missing,
    Damaged { bytes: Vec<u8>, reason: String },
    Good { bytes: Vec<u8>, settings: Settings },
}

/// The settings in force, and the main file's bytes with the name a save must keep them under.
struct Current {
    loaded: Loaded,
    keep: Option<(&'static str, Vec<u8>)>,
}

impl SettingsStore {
    /// `folder` is [`Paths::config`](crate::paths::Paths::config). The first save creates it.
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
            files: Box::new(DiskFiles),
            lock_wait: LOCK_WAIT,
        }
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// Differs after every save, so that a reader can tell cheaply when to load again. `None`
    /// without a file.
    pub fn revision(&self) -> Option<Revision> {
        let file = fs::metadata(self.folder.join(MAIN)).ok()?;
        Some(Revision {
            file: file.ino(),
            length: file.len(),
            changed: (file.ctime(), file.ctime_nsec()),
        })
    }

    /// Reads the settings without waiting for a lock and without writing anything. Without any
    /// file these are the defaults. Settings from the backup carry no permissions; see
    /// [`Recovery`].
    ///
    /// # Errors
    /// When neither the main file nor the backup can be used.
    pub fn load(&self) -> Result<Loaded, SettingsError> {
        self.current().map(|current| current.loaded)
    }

    /// Changes the settings as they are on disk now and saves them. Other processes wait
    /// meanwhile, so `change` must be quick; when it fails, nothing is saved.
    ///
    /// Waits up to two seconds for another process, so do not call this on Discord's interface
    /// thread.
    ///
    /// # Errors
    /// When the settings cannot be read, changed or saved.
    pub fn update(
        &self,
        change: impl FnOnce(&mut SettingsEdit<'_>) -> Result<(), SettingError>,
    ) -> Result<Loaded, SettingsError> {
        let _lock = self.lock()?;
        let Current { mut loaded, keep } = self.current()?;
        if loaded.settings.is_read_only() {
            return Err(SettingsError::NewerSchema {
                found: loaded.settings.schema_version(),
            });
        }
        self.refuse_write_protected()?;
        change(&mut SettingsEdit::new(&mut loaded.settings))?;

        if let Some((name, old)) = keep {
            self.replace(name, &old)?;
            if let Some(recovery) = &mut loaded.recovery {
                recovery.kept_as = Some(self.folder.join(name));
            }
        }
        self.replace(MAIN, loaded.settings.to_text().as_bytes())?;
        self.files
            .flush_folder(&self.folder)
            .map_err(|source| SettingsError::NotDurable {
                path: self.folder.clone(),
                source,
            })?;
        Ok(loaded)
    }

    fn current(&self) -> Result<Current, SettingsError> {
        let (problem, keep) = match self.find(MAIN)? {
            Found::Good { bytes, settings } => {
                return Ok(Current {
                    loaded: Loaded {
                        settings,
                        recovery: None,
                    },
                    keep: Some((BACKUP, bytes)),
                });
            }
            Found::Damaged { bytes, reason } => {
                (FileProblem::Damaged { reason }, Some((DAMAGED, bytes)))
            }
            Found::Missing => (FileProblem::Missing, None),
        };
        let backup = match self.find(BACKUP)? {
            Found::Good { mut settings, .. } => {
                let recovery = Some(Recovery {
                    problem,
                    kept_as: None,
                    withdrawn: settings.withdraw_all_permissions(),
                });
                return Ok(Current {
                    loaded: Loaded { settings, recovery },
                    keep,
                });
            }
            Found::Damaged { reason, .. } => FileProblem::Damaged { reason },
            Found::Missing => FileProblem::Missing,
        };
        match (problem, backup) {
            (FileProblem::Missing, FileProblem::Missing) => Ok(Current {
                loaded: Loaded {
                    settings: Settings::default(),
                    recovery: None,
                },
                keep: None,
            }),
            (main, backup) => Err(SettingsError::Damaged { main, backup }),
        }
    }

    fn find(&self, name: &'static str) -> Result<Found, SettingsError> {
        let bytes = match self.files.read(&self.folder.join(name)) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Found::Missing),
            Err(error) => return Err(self.io("read", name)(error)),
        };
        match Settings::parse(&bytes) {
            Ok(settings) => Ok(Found::Good { bytes, settings }),
            Err(ParseError::Damaged { reason }) => Ok(Found::Damaged { bytes, reason }),
            Err(ParseError::Newer { found }) => Err(SettingsError::NewerSchema { found }),
        }
    }

    /// Puts a complete file in place, so that a reader finds the old content or the new one.
    fn replace(&self, name: &'static str, content: &[u8]) -> Result<(), SettingsError> {
        let temporary = self.folder.join(TEMPORARY);
        self.files
            .write(&temporary, content)
            .map_err(self.io("write", TEMPORARY))?;
        self.files
            .flush(&temporary)
            .map_err(self.io("flush", TEMPORARY))?;
        self.files
            .rename(&temporary, &self.folder.join(name))
            .map_err(self.io("replace", name))
    }

    /// A rename would replace the file in spite of its mode.
    fn refuse_write_protected(&self) -> Result<(), SettingsError> {
        let path = self.folder.join(MAIN);
        match fs::metadata(&path) {
            Ok(metadata) if metadata.permissions().readonly() => {
                Err(SettingsError::WriteProtected { path })
            }
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(self.io("inspect", MAIN)(error)),
        }
    }

    pub(super) fn lock(&self) -> Result<Lock, SettingsError> {
        fs::create_dir_all(&self.folder).map_err(self.io("create the folder of", MAIN))?;
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.folder.join(LOCK))
            .map_err(self.io("open", LOCK))?;
        let started = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(Lock(file)),
                Err(TryLockError::Error(error)) => return Err(self.io("lock", LOCK)(error)),
                Err(TryLockError::WouldBlock) => {
                    let waited = started.elapsed();
                    if waited >= self.lock_wait {
                        return Err(SettingsError::Busy { waited });
                    }
                    thread::sleep(LOCK_RETRY);
                }
            }
        }
    }

    fn io(&self, action: &'static str, name: &str) -> impl FnOnce(io::Error) -> SettingsError {
        let path = self.folder.join(name);
        move |source| SettingsError::Io {
            action,
            path,
            source,
        }
    }
}
