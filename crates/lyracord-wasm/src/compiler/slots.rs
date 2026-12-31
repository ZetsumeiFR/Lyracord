use std::sync::{Arc, Condvar, Mutex, PoisonError};

/// Registration is already off the interface thread. Queue there rather than
/// faulting an approved plugin or starting an unbounded set of native compilers.
#[derive(Default)]
pub(crate) struct Slots {
    state: Mutex<State>,
    changed: Condvar,
}
#[derive(Default)]
struct State {
    next: u64,
    serving: u64,
    in_use: usize,
}
pub(crate) struct Lease(Arc<Slots>);
/// The two slots of this process, whatever number of sandboxes it opens.
pub(crate) fn shared() -> Arc<Slots> {
    static SLOTS: std::sync::OnceLock<Arc<Slots>> = std::sync::OnceLock::new();
    SLOTS.get_or_init(Default::default).clone()
}
impl Slots {
    pub(crate) fn acquire(self: &Arc<Self>, on_wait: impl FnOnce()) -> Lease {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let ticket = state.next;
        state.next = state.next.wrapping_add(1);
        if ticket != state.serving || state.in_use == 2 {
            on_wait();
        }
        let mut state = self
            .changed
            .wait_while(state, |s| ticket != s.serving || s.in_use == 2)
            .unwrap_or_else(PoisonError::into_inner);
        state.serving = state.serving.wrapping_add(1);
        state.in_use += 1;
        self.changed.notify_all();
        Lease(self.clone())
    }
    #[cfg(test)]
    pub(super) fn occupied(&self) -> usize {
        self.state.lock().unwrap().in_use
    }
}
impl Drop for Lease {
    fn drop(&mut self) {
        self.0
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .in_use -= 1;
        self.0.changed.notify_all();
    }
}
