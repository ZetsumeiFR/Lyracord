//! The clock that ends calls of plugins which take too long. It stands still while none runs, because
//! every tick wakes the processor.
//!
//! No call runs without it. A call is counted under the lock before its first step, and until after
//! its last. The thread of the clock rests only when it has seen, under the same lock, that the count
//! is zero, and giving up the lock and resting are one step for a [`Condvar`]. So a call either comes
//! first, and then the thread does not rest, or it finds the thread resting and wakes it. When calls
//! overlap, the count stays above zero. A thread that the system holds up between two ticks reads the
//! count afterwards, so what began and ended meanwhile does not matter. While it is held up no tick
//! comes, as with any clock; the fuel ends a call even then.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

#[derive(Default)]
pub(crate) struct Clock {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    calls: usize,
    is_over: bool,
    #[cfg(test)]
    rests: usize,
}

/// As long as it exists, the clock ticks.
pub(crate) struct Ticking(Arc<Clock>);

impl Clock {
    pub(crate) fn start(self: &Arc<Self>) -> Ticking {
        self.state().calls += 1;
        self.changed.notify_all();
        Ticking(self.clone())
    }

    /// Calls `tick`, which takes as long as a tick does, until the clock is [over](Self::end).
    pub(crate) fn run(&self, mut tick: impl FnMut()) {
        while self.wait_for_call() {
            tick();
        }
    }

    /// For the end of the sandbox.
    pub(crate) fn end(&self) {
        self.state().is_over = true;
        self.changed.notify_all();
    }

    fn wait_for_call(&self) -> bool {
        let rest = |state: &mut State| {
            let rests = state.calls == 0 && !state.is_over;
            #[cfg(test)]
            if rests {
                state.rests += 1;
                self.changed.notify_all();
            }
            rests
        };
        let state = self.changed.wait_while(self.state(), rest);
        !state.unwrap_or_else(PoisonError::into_inner).is_over
    }

    /// A panic cannot leave it half changed.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Ticking {
    fn drop(&mut self) {
        self.0.state().calls -= 1;
    }
}

#[cfg(test)]
mod tests;
