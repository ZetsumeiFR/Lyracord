//! The end of the process.
//!
//! The client ends with `_exit`, also after a proper shutdown, and that runs no exit function. So the library
//! provides `_exit` itself, and registers for `exit` as well. Both only ask one of Lyracord's own threads
//! for the last work and wait for it, but not for long. That makes them safe in a signal handler too,
//! whatever it interrupted: they take no lock and no memory.

use std::ffi::c_int;
use std::process;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicU8, Ordering};
use std::thread::Thread;

use crate::gate::close_all;

/// How long to wait, in milliseconds.
const PATIENCE: u32 = 1500;

/// The process that has the marker. A child without a program of its own shares this code.
static OWNER: OnceLock<u32> = OnceLock::new();
/// The thread that does the last work.
static WORKER: OnceLock<Thread> = OnceLock::new();
static STEP: AtomicU8 = AtomicU8::new(RUNNING);
/// What the process ends with.
static CODE: AtomicI32 = AtomicI32::new(0);
const RUNNING: u8 = 0;
const ASKED: u8 = 1;
const DONE: u8 = 2;

/// Registers for the end by `exit`. The client registers its own functions later, and they run in the
/// opposite order, so this one runs after them.
pub(crate) fn register() {
    if OWNER.set(process::id()).is_err() {
        return;
    }
    // SAFETY: the function given lives as long as the library, which is never unloaded. If there is no
    // room for it, the launcher still learns how the process ended.
    #[cfg(target_os = "linux")]
    unsafe {
        use std::ffi::c_void;
        unsafe extern "C" {
            fn on_exit(leave: extern "C" fn(c_int, *mut c_void), argument: *mut c_void) -> c_int;
        }
        extern "C" fn leave(code: c_int, _: *mut c_void) {
            last_work(code);
        }
        on_exit(leave, std::ptr::null_mut());
    }
    // SAFETY: as above. The code is not known here; the launcher corrects it.
    #[cfg(not(target_os = "linux"))]
    unsafe {
        extern "C" fn leave() {
            last_work(0);
        }
        libc::atexit(leave);
    }
}

/// The thread is unparked when the process ends. [`asked`] then has the exit code.
pub(crate) fn leave_last_work_to(worker: Thread) -> &'static Thread {
    WORKER.get_or_init(|| worker)
}

/// The exit code, once the process ends.
pub(crate) fn asked() -> Option<c_int> {
    (STEP.load(Ordering::Acquire) != RUNNING).then(|| CODE.load(Ordering::Acquire))
}

pub(crate) fn work_is_done() {
    STEP.store(DONE, Ordering::Release);
}

/// What the library puts in the place of the system's `_exit`.
pub fn exit_at_once(code: c_int) -> ! {
    last_work(code);
    #[cfg(target_os = "linux")]
    loop {
        // Not the system's function, which is this one now.
        // SAFETY: ends the process, as the caller asked.
        unsafe { libc::syscall(libc::SYS_exit_group, code) };
    }
    // SAFETY: as above.
    #[cfg(not(target_os = "linux"))]
    unsafe {
        libc::_exit(code)
    }
}

fn last_work(code: c_int) {
    if OWNER.get() != Some(&process::id()) {
        return;
    }
    // No plugin starts to work on an event any more, so nothing new comes to the storage.
    close_all();
    let Some(worker) = WORKER.get() else { return };
    // Before the step, which the worker may see at once.
    CODE.store(code, Ordering::Release);
    let asked = STEP.compare_exchange(RUNNING, ASKED, Ordering::AcqRel, Ordering::Acquire);
    if asked.is_err() {
        return;
    }
    worker.unpark();
    let millisecond = libc::timespec {
        tv_sec: 0,
        tv_nsec: 1_000_000,
    };
    for _ in 0..PATIENCE {
        if STEP.load(Ordering::Acquire) == DONE {
            return;
        }
        // SAFETY: the time is valid, and nothing is written back.
        unsafe { libc::nanosleep(&raw const millisecond, std::ptr::null_mut()) };
    }
}
