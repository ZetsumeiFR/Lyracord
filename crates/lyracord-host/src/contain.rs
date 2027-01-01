//! Panics of Lyracord's own code.

use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNT: AtomicU64 = AtomicU64::new(0);
/// File name and line of the last one.
static LAST: Mutex<Option<(String, u32)>> = Mutex::new(None);

/// `None` when `call` panicked. What it was working on may be half done.
pub(crate) fn contain<T>(call: impl FnOnce() -> T) -> Option<T> {
    match panic::catch_unwind(AssertUnwindSafe(call)) {
        Ok(result) => Some(result),
        Err(payload) => {
            // Dropping a payload can panic again.
            std::mem::forget(payload);
            None
        }
    }
}

/// Replaces the printing of panic messages. This is the library's own copy of the standard library:
/// the client's panics are not affected.
pub(crate) fn silence() {
    panic::set_hook(Box::new(|panic| {
        COUNT.fetch_add(1, Ordering::Relaxed);
        // Not waiting for the lock: this may be a panic while it is held.
        if let (Some(place), Ok(mut last)) = (panic.location(), LAST.try_lock()) {
            // The whole path would name a folder of whoever built Lyracord.
            let file = Path::new(place.file()).file_name();
            let file = file.unwrap_or_default().to_string_lossy().into_owned();
            *last = Some((file, place.line()));
        }
    }));
}

/// How many panics there were, and where the last one was.
pub(crate) fn panics() -> (u64, Option<String>) {
    let last = LAST.lock().ok().and_then(|last| last.clone());
    let last = last.map(|(file, line)| format!("{file}:{line}"));
    (COUNT.load(Ordering::Relaxed), last)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Bomb;

    impl Drop for Bomb {
        fn drop(&mut self) {
            panic!("again");
        }
    }

    #[test]
    fn a_panic_is_caught_even_when_its_payload_panics() {
        assert_eq!(contain(|| 1), Some(1));
        assert_eq!(contain(|| -> u32 { panic!("private") }), None);
        assert_eq!(contain(|| -> u32 { panic::panic_any(Bomb) }), None);
    }
}
