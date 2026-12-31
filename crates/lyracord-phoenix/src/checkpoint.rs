//! Lets a test stop the store between two changes to the disk, as a kill would.

use std::fs::File;
use std::io;

/// Makes the contents survive a power failure. Tests simulate kills, which need no such care, and
/// would spend most of their time waiting for the disk.
pub(crate) fn sync(file: &File) -> io::Result<()> {
    if cfg!(test) { Ok(()) } else { file.sync_all() }
}

#[cfg(not(test))]
#[inline]
pub(crate) fn reached() {}

/// Counts the journal entries that are looked at, for tests that pin the amount of work.
#[cfg(not(test))]
#[inline]
pub(crate) fn examined() {}

#[cfg(test)]
pub(crate) use injected::{count_examined, examined, reached, run_until};

#[cfg(test)]
mod injected {
    use std::cell::Cell;
    use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

    thread_local! {
        static LEFT: Cell<Option<usize>> = const { Cell::new(None) };
        static EXAMINED: Cell<usize> = const { Cell::new(0) };
    }

    struct Stopped;

    pub(crate) fn reached() {
        LEFT.with(|left| match left.get() {
            None => {}
            // No panic hook runs, and the store has no clean-up that unwinding could trigger.
            Some(0) => resume_unwind(Box::new(Stopped)),
            Some(count) => left.set(Some(count - 1)),
        });
    }

    pub(crate) fn examined() {
        EXAMINED.set(EXAMINED.get() + 1);
    }

    /// How many journal entries `action` looks at.
    pub(crate) fn count_examined(action: impl FnOnce()) -> usize {
        let before = EXAMINED.get();
        action();
        EXAMINED.get() - before
    }

    /// Runs `action` until it has passed `count` checkpoints. Returns nothing if it was stopped.
    pub(crate) fn run_until<T>(count: usize, action: impl FnOnce() -> T) -> Option<T> {
        LEFT.set(Some(count));
        let result = catch_unwind(AssertUnwindSafe(action));
        LEFT.set(None);
        match result {
            Ok(value) => Some(value),
            Err(payload) if payload.is::<Stopped>() => None,
            Err(payload) => resume_unwind(payload),
        }
    }
}
