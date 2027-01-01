//! Runs the client, learns how it ends, and follows it when it starts itself again.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use lyracord_core::recovery::End;
use rustix::io::Errno;
use rustix::process::{Pid, Signal, WaitOptions, WaitStatus, kill_process, wait};
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
use signal_hook::iterator::Signals;

/// A helper of the client waits for its end before it starts the next one.
const RESTART: Duration = Duration::from_secs(3);
const LOOK_AGAIN: Duration = Duration::from_millis(10);

pub struct Ended {
    pub pid: u32,
    pub end: End,
}

impl Ended {
    /// As a shell gives it.
    pub fn code(&self) -> u8 {
        let code = match self.end {
            End::Exit(code) => code,
            End::Signal(signal) => 128 + signal,
        };
        u8::try_from(code).unwrap_or(u8::MAX)
    }
}

/// A running client below this process.
pub struct Client {
    pid: u32,
    /// The child of this process that is the client, or that started it and passes its end on.
    child: Pid,
    /// The client as the target of signals. `None` once its process id may belong to another process.
    target: Arc<Mutex<Option<Pid>>>,
}

/// Starts the client. From then on a request to end goes to the client, and this process stays to see
/// what comes of it.
pub fn start(mut command: Command) -> io::Result<Client> {
    // What a client leaves behind, such as the next client, becomes a child of this process.
    #[cfg(target_os = "linux")]
    rustix::process::set_child_subreaper(Some(rustix::process::getpid()))?;
    let target = Arc::new(Mutex::new(None));
    // Before the start, so that no signal can end this process alone.
    let signals = Signals::new([SIGHUP, SIGINT, SIGQUIT, SIGTERM])?;
    let child = Pid::from_child(&command.spawn()?);
    *locked(&target) = Some(child);
    let forward_to = Arc::clone(&target);
    // Until the end of this process.
    thread::spawn(move || forward(signals, &forward_to));
    Ok(Client {
        pid: child.as_raw_pid().unsigned_abs(),
        child,
        target,
    })
}

fn locked(target: &Mutex<Option<Pid>>) -> MutexGuard<'_, Option<Pid>> {
    target.lock().unwrap_or_else(PoisonError::into_inner)
}

fn forward(mut signals: Signals, target: &Mutex<Option<Pid>>) {
    for signal in &mut signals {
        let signal = match signal {
            SIGHUP => Signal::HUP,
            SIGTERM => Signal::TERM,
            // A terminal sends these to the client as well.
            _ => continue,
        };
        if let Some(pid) = *locked(target) {
            // It may be ending already.
            let _ = kill_process(pid, signal);
        }
    }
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
                        end: end(status),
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

fn end(status: WaitStatus) -> End {
    match (status.exit_status(), status.terminating_signal()) {
        (Some(code), _) => End::Exit(code),
        (None, signal) => End::Signal(signal.unwrap_or_default()),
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
