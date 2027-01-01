//! Runs the client as a child of this process.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::process::{Pid, WaitOptions, wait};
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
use signal_hook::iterator::Signals;

use super::{Ended, Target, end, forward, locked};

/// A helper of the client waits for its end before it starts the next one.
const RESTART: Duration = Duration::from_secs(3);
const LOOK_AGAIN: Duration = Duration::from_millis(10);

/// A running client below this process.
pub struct Client {
    pid: u32,
    /// The child of this process that is the client, or that started it and passes its end on.
    child: Pid,
    /// The client as the target of signals. `None` once its process id may belong to another process.
    target: Arc<Target>,
}

/// Starts the client. From then on a request to end goes to the client, and this process stays to see
/// what comes of it.
pub fn start(mut command: Command) -> io::Result<Client> {
    // What a client leaves behind, such as the next client, becomes a child of this process.
    rustix::process::set_child_subreaper(Some(rustix::process::getpid()))?;
    let target = Arc::new(Target::default());
    // Before the start, so that no signal can end this process alone.
    let signals = Signals::new([SIGHUP, SIGINT, SIGQUIT, SIGTERM])?;
    let child = Pid::from_child(&command.spawn()?);
    *locked(&target) = Some(child);
    let forward_to = Arc::clone(&target);
    // Until the end of this process.
    thread::spawn(move || forward(signals, &forward_to, &[]));
    Ok(Client {
        pid: child.as_raw_pid().unsigned_abs(),
        child,
        target,
    })
}

impl Client {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// Waits for the end of the client.
    pub fn wait(&self) -> io::Result<Ended> {
        loop {
            match wait(WaitOptions::empty()) {
                Ok(Some((pid, status))) if pid == self.child => {
                    *locked(&self.target) = None;
                    return Ok(Ended {
                        pid: self.pid,
                        end: end(status.as_raw()),
                    });
                }
                // Something else that the client left behind has ended.
                Ok(_) | Err(Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// Looks for the next client after the end of this one. `program` is its file.
    pub fn successor(&self, program: &Path) -> Option<Self> {
        let started = Instant::now();
        loop {
            if let Some((pid, child)) = find(program) {
                *locked(&self.target) = Some(pid);
                return Some(Self {
                    pid: pid.as_raw_pid().unsigned_abs(),
                    child,
                    target: Arc::clone(&self.target),
                });
            }
            // Without a child there is nothing that could still start one.
            if wait(WaitOptions::NOHANG).is_err() || started.elapsed() >= RESTART {
                return None;
            }
            thread::sleep(LOOK_AGAIN);
        }
    }
}

/// A process that runs the program, and the child of this process it descends from.
fn find(program: &Path) -> Option<(Pid, Pid)> {
    let mut pending: Vec<_> = children(std::process::id())
        .into_iter()
        .map(|child| (child, child))
        .collect();
    while let Some((pid, child)) = pending.pop() {
        if self::program(pid).is_some_and(|running| running == program) {
            let known = |pid: u32| Pid::from_raw(i32::try_from(pid).ok()?);
            return Some((known(pid)?, known(child)?));
        }
        pending.extend(children(pid).into_iter().map(|next| (next, child)));
    }
    None
}

/// The real path of the program that a process runs.
pub fn program(pid: u32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{pid}/exe")).ok()
}

/// Empty where the system does not say.
fn children(pid: u32) -> Vec<u32> {
    let threads = fs::read_dir(format!("/proc/{pid}/task"));
    let threads = threads.into_iter().flatten().flatten();
    threads
        .filter_map(|thread| fs::read_to_string(thread.path().join("children")).ok())
        .flat_map(|list| {
            let pids = list.split_whitespace().map(str::parse);
            pids.filter_map(Result::ok).collect::<Vec<_>>()
        })
        .collect()
}
