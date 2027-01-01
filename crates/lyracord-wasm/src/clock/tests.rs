use super::*;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Only a broken clock needs this long.
const WAIT: Duration = Duration::from_secs(30);

/// A clock whose every tick waits for the test, as one does that the system holds up.
struct Held {
    clock: Arc<Clock>,
    ticks: Receiver<()>,
    go_on: Sender<()>,
    thread: JoinHandle<()>,
}

impl Held {
    fn new() -> Self {
        let clock = Arc::new(Clock::default());
        let (arrive, ticks) = channel();
        let (go_on, held) = channel();
        let running = clock.clone();
        let thread = thread::spawn(move || {
            running.run(|| {
                arrive.send(()).unwrap();
                held.recv().unwrap();
            });
        });
        Self {
            clock,
            ticks,
            go_on,
            thread,
        }
    }

    /// Waits for a tick and holds it.
    fn tick(&self) {
        self.ticks
            .recv_timeout(WAIT)
            .expect("the clock stands still");
    }

    fn release(&self) {
        self.go_on.send(()).unwrap();
    }

    /// Releases the tick after the last call and waits until the thread rests.
    fn rest(&self) {
        let state = self.clock.state();
        let before = state.rests;
        self.release();
        let (state, _) = self
            .clock
            .changed
            .wait_timeout_while(state, WAIT, |state| state.rests == before)
            .unwrap();
        assert!(state.rests > before, "the clock goes on without a call");
    }

    fn end(self) {
        self.clock.end();
        drop(self.go_on);
        self.thread.join().unwrap();
    }
}

#[test]
fn it_ticks_during_calls_and_rests_between_them() {
    let held = Held::new();
    for _ in 0..3 {
        let call = held.clock.start();
        for _ in 0..3 {
            held.tick();
            held.release();
        }
        held.tick();
        drop(call);
        held.rest();
        assert!(held.ticks.try_recv().is_err());
    }
    held.end();
}

#[test]
fn it_goes_on_when_calls_overlap_or_change_while_it_is_held_up() {
    let held = Held::new();
    let first = held.clock.start();
    held.tick();
    // One begins before the other ends.
    let second = held.clock.start();
    drop(first);
    held.release();
    held.tick();
    // One ends, then another begins, and the clock sees neither.
    drop(second);
    let third = held.clock.start();
    held.release();
    held.tick();
    held.release();
    held.tick();
    drop(third);
    held.release();
    held.end();
}

#[test]
fn every_call_gets_its_ticks_however_they_meet() {
    let clock = Arc::new(Clock::default());
    let ticks = Arc::new((Mutex::new(0_u64), Condvar::new()));
    let (running, counted) = (clock.clone(), ticks.clone());
    let thread = thread::spawn(move || {
        running.run(|| {
            *counted.0.lock().unwrap() += 1;
            counted.1.notify_all();
        });
    });
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..5_000 {
                    let _ticking = clock.start();
                    let count = ticks.0.lock().unwrap();
                    let before = *count;
                    // The second one began after the call did.
                    let (count, _) = ticks
                        .1
                        .wait_timeout_while(count, WAIT, |count| *count < before + 2)
                        .unwrap();
                    assert!(*count >= before + 2, "a call without a clock");
                }
            });
        }
    });
    clock.end();
    thread.join().unwrap();
}
