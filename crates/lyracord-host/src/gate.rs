//! What stands between a hooked function and Lyracord's code.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use lyracord_api::SiteId;
use lyracord_hook::abort_on_unwind;

use crate::contain::contain;
use crate::probe::Point;
use crate::{boot, marker};

/// Set when the process ends: from then on every hooked function runs as if it were not hooked.
static CLOSED: AtomicBool = AtomicBool::new(false);

pub(crate) fn close_all() {
    CLOSED.store(true, Ordering::Release);
}

/// Whether the process ends.
pub(crate) fn is_closed() -> bool {
    CLOSED.load(Ordering::Acquire)
}

/// What Lyracord decided about one call of a hooked function.
#[derive(Clone, Copy, Debug)]
pub enum Step<Arguments, Return> {
    /// Call the original with these.
    Continue(Arguments),
    /// Do not call it, and give the client this.
    Answer(Return),
}

/// Every detour of a site goes through the site's gate and does nothing outside it.
#[derive(Debug)]
pub struct Gate {
    site: SiteId,
    hits: AtomicU64,
    is_off: AtomicBool,
    /// Why, for the user.
    reason: Mutex<Option<&'static str>>,
    was_called: AtomicBool,
}

/// Takes the site's name out of the marker again.
struct FirstCall(SiteId);

impl Drop for FirstCall {
    fn drop(&mut self) {
        // If this fails, a later crash of the client is blamed on this site. That turns off one site
        // too many, and never one too few.
        drop(marker::unname(self.0));
    }
}

impl Gate {
    pub(crate) const fn new(site: SiteId) -> Self {
        Self {
            site,
            hits: AtomicU64::new(0),
            is_off: AtomicBool::new(false),
            reason: Mutex::new(None),
            was_called: AtomicBool::new(false),
        }
    }

    /// Runs one call of a hooked function. `ours` decides, and `original` calls the function as it was,
    /// at most once.
    ///
    /// When `ours` panics, the original gets the arguments of the client, and the site does nothing
    /// any more until the next start. `ours` must not wait on the interface thread.
    ///
    /// Only the first call of each site waits, for the lock of the marker file: once to write the site's name
    /// and once to take it out, each time for 2 s at most. That is very unlikely. While the client runs, only
    /// its own threads use the lock, at these first calls and once when the client counts as healthy, each time
    /// for well under a millisecond. So another thread must be there at the same moment and lose the processor
    /// just then. The name has to be on the disk before the call: after a crash it tells which site to turn
    /// off. Going on without it would send the call past the plugins, such as a message that they should change.
    pub fn pass<Arguments: Copy, Return>(
        &self,
        arguments: Arguments,
        ours: impl FnOnce(Arguments) -> Step<Arguments, Return>,
        original: impl FnOnce(Arguments) -> Return,
    ) -> Return {
        let original = |arguments| abort_on_unwind(|| original(arguments));
        if self.is_off.load(Ordering::Acquire) || is_closed() {
            return original(arguments);
        }
        self.hits.fetch_add(1, Ordering::Relaxed);
        // Named until the original has returned: a wrong signature often shows only then.
        let first = !self.was_called.swap(true, Ordering::AcqRel);
        let _named = if first {
            match contain(|| self.name()) {
                Some(Some(named)) => Some(named),
                Some(None) | None => {
                    self.turn_off("the marker for the recovery could not be written");
                    return original(arguments);
                }
            }
        } else {
            None
        };
        match contain(|| ours(arguments)) {
            Some(Step::Continue(arguments)) => original(arguments),
            Some(Step::Answer(answer)) => answer,
            None => {
                self.turn_off("Lyracord's code for this site failed");
                original(arguments)
            }
        }
    }

    fn name(&self) -> Option<FirstCall> {
        marker::name(self.site).ok()?;
        let named = FirstCall(self.site);
        boot::probe().reach(Point::FirstCall(self.site));
        Some(named)
    }

    fn turn_off(&self, reason: &'static str) {
        self.is_off.store(true, Ordering::Release);
        // The first reason counts; the lock is never held for longer than this.
        if let Ok(mut known) = self.reason.lock() {
            known.get_or_insert(reason);
        }
    }

    pub(crate) fn hits(&self) -> u64 {
        self.hits.load(Ordering::Relaxed)
    }

    /// Why the site stopped working since it was installed.
    pub(crate) fn failure(&self) -> Option<&'static str> {
        *self.reason.lock().ok()?
    }
}
