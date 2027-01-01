use std::cmp::Ordering;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::State;
use crate::files;

const SCHEMA_VERSION: u32 = 1;
const FILE: &str = "recovery.json";
const SET_ASIDE: &str = "recovery.damaged.json";
/// Held for the time of one change.
const LOCK: &str = "recovery.lock";
/// Held for as long as a client with Lyracord runs.
const RUNNING: &str = "running.lock";
/// Held by the launcher for as long as its client runs, and names that client.
const LAUNCH: &str = "launch.lock";
/// Far more than eight sites need.
const LARGEST_FILE: u64 = 64 * 1024;

/// A change takes well under a millisecond. But on a busy computer a process can lose the processor while it
/// holds the lock: 0.9 s were seen. Giving up turns off a site or all of Lyracord until the next start, which
/// is worse than a client that waits. `Gate::pass` in `lyracord-host` tells where its interface thread can.
const LOCK_WAIT: Duration = Duration::from_secs(2);
const LOCK_RETRY: Duration = Duration::from_millis(1);

/// The launcher writes the end of a client down within a millisecond, unless it has to wait for the lock.
const END_WAIT: Duration = LOCK_WAIT.saturating_add(Duration::from_secs(1));

/// Which start of the computer this is. Empty where the system does not say: then an end that
/// nobody saw counts as a kill, not as a power cut.
pub fn boot_id() -> String {
    fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map(|id| id.trim().to_owned())
        .unwrap_or_default()
}

/// The file with the [`State`], in [`Paths::data`](crate::paths::Paths::data).
#[derive(Clone, Debug)]
pub struct RecoveryFile {
    folder: PathBuf,
}

#[derive(Serialize)]
struct Written<'a> {
    schema_version: u32,
    #[serde(flatten)]
    state: &'a State,
}

#[derive(Deserialize)]
struct Schema {
    schema_version: u32,
}

impl RecoveryFile {
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
        }
    }

    /// What is written now.
    ///
    /// # Errors
    /// When there is something that cannot be read. A damaged file is no error, see [`super`].
    pub fn load(&self) -> io::Result<State> {
        let bytes = match files::read(&self.folder.join(FILE), LARGEST_FILE) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(State::default()),
            Err(error) => return Err(error),
        };
        let Ok(Schema { schema_version }) = serde_json::from_slice(&bytes) else {
            return Ok(State::damaged());
        };
        match schema_version.cmp(&SCHEMA_VERSION) {
            // Written by an older version, so this one is a new chance for everything.
            Ordering::Less => Ok(State::default()),
            Ordering::Equal => {
                Ok(serde_json::from_slice(&bytes).unwrap_or_else(|_| State::damaged()))
            }
            // Written over, it would lose its counters each time that the two versions take turns.
            Ordering::Greater => Err(io::ErrorKind::Unsupported.into()),
        }
    }

    /// Makes room for a new file when there is something that [`load`](Self::load) cannot read, such as a
    /// file that is far too large, that belongs to someone else or that a newer version has written. It is
    /// kept under another name.
    ///
    /// # Errors
    /// When it cannot be renamed.
    pub fn set_aside_unreadable(&self) -> io::Result<()> {
        match self.load() {
            Ok(_) => Ok(()),
            Err(_) => fs::rename(self.folder.join(FILE), self.folder.join(SET_ASIDE)),
        }
    }

    /// What is written once the end of the client before this process is known. A client that starts
    /// itself again can be faster than the launcher, which learns of the end at the same moment.
    ///
    /// # Errors
    /// As [`load`](Self::load).
    pub fn wait_for_end(&self, pid: u32, boot: &str) -> io::Result<()> {
        let started = Instant::now();
        while self.load()?.awaits_end(pid, boot) && started.elapsed() < END_WAIT {
            thread::sleep(LOCK_RETRY);
        }
        Ok(())
    }

    /// Changes what is written now, one process after the other.
    ///
    /// # Errors
    /// When the state cannot be read or written. The file is as it was then.
    pub fn change<T>(&self, change: impl FnOnce(&mut State) -> T) -> io::Result<T> {
        create_private(&self.folder)?;
        let lock = open_lock(&self.folder.join(LOCK))?;
        let started = Instant::now();
        loop {
            match lock.try_lock() {
                Ok(()) => break,
                Err(TryLockError::Error(error)) => return Err(error),
                Err(TryLockError::WouldBlock) if started.elapsed() >= LOCK_WAIT => {
                    return Err(io::ErrorKind::TimedOut.into());
                }
                Err(TryLockError::WouldBlock) => thread::sleep(LOCK_RETRY),
            }
        }
        let mut state = self.load()?;
        let result = change(&mut state);
        let content = serde_json::to_vec_pretty(&Written {
            schema_version: SCHEMA_VERSION,
            state: &state,
        })?;
        files::replace(&self.folder.join(FILE), &content)?;
        // Closing alone is not enough: a process that another thread is starting holds a copy of the
        // descriptor for a moment.
        lock.unlock()?;
        Ok(result)
    }
}

/// A right that one process at a time has. It ends with the process.
#[derive(Debug)]
pub struct ProcessLock(File);

impl ProcessLock {
    /// The right to be the one client with Lyracord. `None` when a client has it.
    ///
    /// # Errors
    /// When the lock file cannot be opened.
    pub fn running(folder: &Path) -> io::Result<Option<Self>> {
        Self::take(folder, RUNNING)
    }

    /// The right to start the client. `None` when another launcher has it.
    ///
    /// # Errors
    /// As [`running`](Self::running).
    pub fn launch(folder: &Path) -> io::Result<Option<Self>> {
        Self::take(folder, LAUNCH)
    }

    fn take(folder: &Path, name: &str) -> io::Result<Option<Self>> {
        create_private(folder)?;
        let file = open_lock(&folder.join(name))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self(file))),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    /// Tells other launchers which client this one started, or that it has none.
    ///
    /// # Errors
    /// When the lock file cannot be written.
    pub fn name_client(&self, pid: Option<u32>) -> io::Result<()> {
        self.0.set_len(0)?;
        match pid {
            Some(pid) => {
                let text = format!("{pid} {}", uptime().as_secs());
                self.0.write_all_at(text.as_bytes(), 0)
            }
            None => Ok(()),
        }
    }
}

/// The client that the launcher with [`ProcessLock::launch`] has named, and for how long it has run. The
/// caller checks that the process still is the client.
pub fn launched_client(folder: &Path) -> Option<(u32, Duration)> {
    let text = String::from_utf8(files::read(&folder.join(LAUNCH), 64).ok()?).ok()?;
    let (pid, started) = text.split_once(' ')?;
    let started = Duration::from_secs(started.parse().ok()?);
    Some((pid.parse().ok()?, uptime().saturating_sub(started)))
}

/// Since the start of the computer, sleep included. Unlike the clock, nobody sets it back. Zero where the
/// system does not say.
fn uptime() -> Duration {
    let text = fs::read_to_string("/proc/uptime").unwrap_or_default();
    let seconds = text
        .split(['.', ' '])
        .next()
        .and_then(|text| text.parse().ok());
    Duration::from_secs(seconds.unwrap_or_default())
}

impl Drop for ProcessLock {
    fn drop(&mut self) {
        // As above. Should this fail, the lock ends with the last copy.
        drop(self.0.unlock());
    }
}

fn create_private(folder: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
}

fn open_lock(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
}
