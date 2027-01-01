//! Messages of the secret service that wait for their turn.

use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
};

use crate::message::Message;

const MOST_MESSAGES: usize = 64;
const MOST_BYTES: usize = 16 * 1024 * 1024;

/// A queue between the threads of one connection. Looking into the keyring takes time, and the other
/// messages of the connection do not wait for it. Full, it lets the sender wait.
pub(crate) struct Lane {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Default)]
struct State {
    waiting: VecDeque<Message>,
    bytes: usize,
    ended: bool,
}

impl Lane {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::default(),
            changed: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a message, unless the connection ended.
    pub(crate) fn push(&self, message: Message) {
        let full = |state: &mut State| {
            !state.ended
                && !state.waiting.is_empty()
                && (state.waiting.len() >= MOST_MESSAGES
                    || state.bytes + message.length() > MOST_BYTES)
        };
        let state = self.changed.wait_while(self.lock(), full);
        let mut state = state.unwrap_or_else(PoisonError::into_inner);
        if !state.ended {
            state.bytes += message.length();
            state.waiting.push_back(message);
            self.changed.notify_all();
        }
    }

    /// The next message, or nothing once the lane ended and is empty.
    pub(crate) fn next(&self) -> Option<Message> {
        let idle = |state: &mut State| state.waiting.is_empty() && !state.ended;
        let state = self.changed.wait_while(self.lock(), idle);
        let mut state = state.unwrap_or_else(PoisonError::into_inner);
        let message = state.waiting.pop_front()?;
        state.bytes -= message.length();
        self.changed.notify_all();
        Some(message)
    }

    /// Takes no more messages. Those that wait are still handed out.
    pub(crate) fn end(&self) {
        self.lock().ended = true;
        self.changed.notify_all();
    }
}
