//! Runs the client, learns how it ends, and follows it when it starts itself again.

#[cfg_attr(target_os = "linux", path = "supervise_linux.rs")]
#[cfg_attr(target_os = "macos", path = "supervise_mac.rs")]
mod system;

use std::ffi::c_int;
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::sync::{Mutex, MutexGuard, PoisonError};

use lyracord_core::recovery::End;
use rustix::process::{Pid, Signal, kill_process};
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM};
use signal_hook::iterator::Signals;

pub use system::{Client, program, start};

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

/// The client as the target of signals. `None` once its process id may belong to another process.
type Target = Mutex<Option<Pid>>;

fn locked(target: &Target) -> MutexGuard<'_, Option<Pid>> {
    target.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Passes requests to end on to the client. Of those that a terminal sends, only the ones in `keys`: on Linux the
/// terminal sends them to the client as well.
fn forward(mut signals: Signals, target: &Target, keys: &[c_int]) {
    for number in &mut signals {
        let signal = match number {
            SIGHUP => Signal::HUP,
            SIGTERM => Signal::TERM,
            SIGINT if keys.contains(&number) => Signal::INT,
            SIGQUIT if keys.contains(&number) => Signal::QUIT,
            _ => continue,
        };
        if let Some(pid) = *locked(target) {
            // It may be ending already.
            let _ = kill_process(pid, signal);
        }
    }
}

/// From the status that the kernel gives.
fn end(status: c_int) -> End {
    let status = ExitStatus::from_raw(status);
    match (status.code(), status.signal()) {
        (Some(code), _) => End::Exit(code),
        (None, signal) => End::Signal(signal.unwrap_or_default()),
    }
}
