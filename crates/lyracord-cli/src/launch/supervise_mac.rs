//! Has the client started by macOS, learns how it ends, and follows it when it starts itself again.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use lyracord_macos::{Watch, open, running};
use rustix::io::Errno;
use rustix::process::Pid;
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
use signal_hook::iterator::Signals;

use super::{Ended, Target, end, forward, locked};

/// A client that starts itself again asks macOS for it and ends, in either order. Nothing tells whether it did, so
/// this process stays for this long after every end.
const RESTART: Duration = Duration::from_secs(3);
const LOOK_AGAIN: Duration = Duration::from_millis(50);

/// A running client.
pub struct Client {
    pid: u32,
    watch: Watch,
    target: Arc<Target>,
}

/// Starts the client. From then on a request to end goes to the client, and this process stays to see
/// what comes of it. `None` when it has ended already.
pub fn start(app: &Path, arguments: &[OsString]) -> io::Result<Option<Client>> {
    let target = Arc::new(Target::default());
    // Before the start, so that no signal can end this process alone.
    let signals = Signals::new([SIGHUP, SIGINT, SIGQUIT, SIGTERM])?;
    let Some(pid) = open(app, arguments)? else {
        return Ok(None);
    };
    let client = match Client::follow(pid, Arc::clone(&target)) {
        // It ended between the two.
        Err(error) if error.raw_os_error() == Some(Errno::SRCH.raw_os_error()) => return Ok(None),
        client => client?,
    };
    // Until the end of this process. A terminal does not know the client, so it gets these from here as well.
    thread::spawn(move || forward(signals, &target, &[SIGINT, SIGQUIT]));
    Ok(Some(client))
}

impl Client {
    fn follow(pid: u32, target: Arc<Target>) -> io::Result<Self> {
        let watch = Watch::new(pid)?;
        *locked(&target) = i32::try_from(pid).ok().and_then(Pid::from_raw);
        Ok(Self { pid, watch, target })
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Waits for the end of the client.
    pub fn wait(&self) -> io::Result<Ended> {
        let status = self.watch.wait();
        *locked(&self.target) = None;
        Ok(Ended {
            pid: self.pid,
            end: end(status?),
        })
    }

    /// Looks for the next client after the end of this one. `program` is its file.
    pub fn successor(&self, program: &Path) -> Option<Self> {
        let started = Instant::now();
        loop {
            let next = running(program).into_iter().find(|pid| *pid != self.pid);
            // One that has ended already is none to follow.
            let next = next.and_then(|pid| Self::follow(pid, Arc::clone(&self.target)).ok());
            if next.is_some() || started.elapsed() >= RESTART {
                return next;
            }
            thread::sleep(LOOK_AGAIN);
        }
    }
}

/// The real path of the program that a process runs.
pub fn program(pid: u32) -> Option<PathBuf> {
    lyracord_macos::program(pid)
}

#[cfg(test)]
mod tests {
    use lyracord_core::recovery::End;

    use super::*;

    #[test]
    fn the_status_of_the_kernel_is_a_code_or_a_signal() {
        for (status, expected) in [
            (0, End::Exit(0)),
            (3 << 8, End::Exit(3)),
            (15, End::Signal(15)),
            // With a memory image of the process.
            (0x80 | 11, End::Signal(11)),
        ] {
            assert_eq!(end(status), expected);
        }
    }
}
