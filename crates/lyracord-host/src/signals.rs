//! What Lyracord's threads and child processes need of the signal settings.

use std::io;
use std::mem;

/// Faults of the running thread itself. Blocking them would keep the client's own crash handler from
/// seeing a crash in one of Lyracord's threads.
const FAULTS: [libc::c_int; 7] = [
    libc::SIGSEGV,
    libc::SIGBUS,
    libc::SIGILL,
    libc::SIGFPE,
    libc::SIGTRAP,
    libc::SIGABRT,
    libc::SIGSYS,
];

/// Threads that `start` creates take no signal that is meant for the client.
pub(crate) fn blocked<T>(start: impl FnOnce() -> T) -> T {
    // SAFETY: the sets are written before they are read, and only this thread's mask changes.
    let before = unsafe {
        let mut all: libc::sigset_t = mem::zeroed();
        let mut before: libc::sigset_t = mem::zeroed();
        libc::sigfillset(&raw mut all);
        for fault in FAULTS {
            libc::sigdelset(&raw mut all, fault);
        }
        libc::pthread_sigmask(libc::SIG_BLOCK, &raw const all, &raw mut before);
        before
    };
    let result = start();
    // SAFETY: as above.
    unsafe {
        libc::pthread_sigmask(libc::SIG_SETMASK, &raw const before, std::ptr::null_mut());
    }
    result
}

/// Whether the client leaves the end of a child process to whoever started it. If it does not, the
/// system forgets how the child ended, and the helper that compiles plugins cannot be used.
pub(crate) fn children_can_be_awaited() -> io::Result<bool> {
    // SAFETY: only asks; an all-zero `sigaction` is valid.
    let action = unsafe {
        let mut action: libc::sigaction = mem::zeroed();
        if libc::sigaction(libc::SIGCHLD, std::ptr::null(), &raw mut action) != 0 {
            return Err(io::Error::last_os_error());
        }
        action
    };
    Ok(action.sa_sigaction != libc::SIG_IGN && action.sa_flags & libc::SA_NOCLDWAIT == 0)
}
