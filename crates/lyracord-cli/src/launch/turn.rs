//! Who starts the client when `lyracord launch` runs more than once.

use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use lyracord_core::paths::Paths;
use lyracord_core::recovery::{ProcessLock, launched_client};

use super::{Failure, start, supervise};

/// Longer than another launcher needs to start the client, or to see that it does not come back.
const PATIENCE: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(20);

pub enum Turn {
    /// To start the client. Without a lock when the data folder cannot be written, which `prepare` tells.
    Mine(Option<ProcessLock>),
    /// A client runs, for at least this long.
    Theirs(Duration),
}

/// Waits until it is clear.
pub fn take(paths: &Paths) -> Result<Turn, Failure> {
    let managed = fs::canonicalize(start::folder(paths)).unwrap_or_default();
    let started = Instant::now();
    while started.elapsed() < PATIENCE {
        match ProcessLock::launch(&paths.data) {
            Ok(Some(lock)) => {
                // A client whose launcher was killed, or that has none, such as one from the Dock.
                let runs = matches!(ProcessLock::running(&paths.data), Ok(None))
                    || start::is_running(paths);
                return Ok(if runs {
                    Turn::Theirs(Duration::MAX)
                } else {
                    Turn::Mine(Some(lock))
                });
            }
            Ok(None) => {}
            Err(_) => return Ok(Turn::Mine(None)),
        }
        if let Some((pid, age)) = launched_client(&paths.data)
            && supervise::program(pid).is_some_and(|program| program.starts_with(&managed))
        {
            return Ok(Turn::Theirs(age));
        }
        thread::sleep(LOOK_AGAIN);
    }
    Err(Failure::Busy)
}
