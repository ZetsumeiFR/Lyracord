//! Proves the access in the running client, for the tests. It runs only when the library was built with its
//! test switches and one of them asks for it, and uses nothing of the user's.

use std::alloc::Layout;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, Builder};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::Probe;

use super::{
    Block, Frame, NotRun, frame, is_interface_thread, post, request_frame, run, thread as interface,
};

/// For each half: made by Lyracord and freed by the client's code, and the other way round.
const VALUES: usize = 5_000;
const THREADS: usize = 4;
const CLOSURES: usize = 1_000;
/// Pieces of work that wait at any time, and how long each takes. Together far less than a user notices.
const WAITING: usize = 20;
const PIECE: Duration = Duration::from_millis(1);
/// Far more than an open client needs.
const PATIENCE: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
enum State {
    /// For the client's interface thread, or for the self-test to be asked for.
    #[default]
    Waiting,
    Running,
    Passed,
    Failed,
}

/// What `status.json` says about it.
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct Report {
    state: State,
    reason: Option<String>,
    /// Blocks of memory that went through the client's allocator.
    values: usize,
    /// Work that ran on the interface thread, in order.
    closures: usize,
    /// How long all of it took, in milliseconds.
    closures_ms: Option<u128>,
    /// `asked`, or `next` where there is no way to ask.
    frame: Option<&'static str>,
    /// From the request to the client's next change, in milliseconds.
    frame_ms: Option<u128>,
    /// Pieces of work that wait until the client ends.
    waiting: usize,
}

static REPORT: Mutex<Option<Report>> = Mutex::new(None);

pub(crate) fn report() -> Option<Report> {
    REPORT
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn note(change: impl FnOnce(&mut Report)) {
    let mut report = REPORT.lock().unwrap_or_else(PoisonError::into_inner);
    change(report.get_or_insert_default());
}

/// When a test asks for it, starts it once the interface thread takes work, on a thread of its own. Called again
/// and again by the thread that writes the report.
pub(crate) fn start_when_ready(probe: &dyn Probe) {
    static IS_STARTED: AtomicBool = AtomicBool::new(false);
    if IS_STARTED.load(Ordering::Relaxed) || !probe.tests_runtime() {
        return;
    }
    note(|_| ());
    if !interface::is_ready() {
        return;
    }
    IS_STARTED.store(true, Ordering::Relaxed);
    note(|report| report.state = State::Running);
    let keeps_waiting = probe.keeps_work_waiting();
    let all = move || {
        test()?;
        if keeps_waiting {
            keep_waiting()
        } else {
            Ok(())
        }
    };
    let started = Builder::new()
        .name("lyracord-self-test".into())
        .spawn(move || {
            let result = crate::contain::contain(all).unwrap_or_else(|| Err("it panicked".into()));
            note(|report| match result {
                Ok(()) => report.state = State::Passed,
                Err(reason) => {
                    report.state = State::Failed;
                    report.reason = Some(reason);
                }
            });
        });
    if started.is_err() {
        note(|report| report.state = State::Failed);
    }
}

fn test() -> Result<(), String> {
    memory()?;
    closures()?;
    frames()
}

fn failed(what: &str, error: impl std::fmt::Display) -> String {
    format!("{what}: {error}")
}

/// Every thread makes blocks and hands each to the next thread, which checks and frees it.
fn memory() -> Result<(), String> {
    let (senders, receivers): (Vec<_>, Vec<_>) = (0..THREADS)
        .map(|_| sync_channel::<(u8, Block)>(64))
        .unzip();
    thread::scope(|scope| {
        let workers: Vec<_> = receivers
            .into_iter()
            .enumerate()
            .map(|(number, receiver)| {
                let next = senders[(number + 1) % THREADS].clone();
                let maker = scope.spawn(move || make(number, &next));
                let checker = scope.spawn(move || {
                    receiver.iter().try_fold(0, |count, (mark, block)| {
                        let is_whole = block.bytes().iter().all(|byte| *byte == mark);
                        is_whole.then_some(count + 1).ok_or("a block was changed")
                    })
                });
                (maker, checker)
            })
            .collect();
        drop(senders);
        for (maker, checker) in workers {
            maker.join().map_err(|_| "a thread panicked")??;
            let count = checker.join().map_err(|_| "a thread panicked")??;
            note(|report| report.values += count);
        }
        Ok::<(), String>(())
    })?;
    let values = report().unwrap_or_default().values;
    if values == 2 * VALUES {
        Ok(())
    } else {
        Err(format!("{values} blocks came back"))
    }
}

fn make(number: usize, next: &SyncSender<(u8, Block)>) -> Result<(), String> {
    for round in 0..VALUES / THREADS {
        // From one byte to some pages, with every alignment that the client uses.
        let size = (round * 37 + number) % 9_000 + 1;
        let layout = Layout::from_size_align(size, 1 << (round % 8))
            .map_err(|error| failed("layout", error))?;
        let mark = u8::try_from(round % 251).unwrap_or(0);
        let mut block = Block::zeroed(layout).map_err(|error| failed("memory", error))?;
        if block.bytes().iter().any(|byte| *byte != 0) {
            return Err("a new block is not empty".into());
        }
        block.bytes_mut().fill(mark);
        let ours = Block::copy_of(block.bytes()).map_err(|error| failed("memory", error))?;
        // Given away and taken back, as the client would do it with the same functions.
        let start = block.give();
        // SAFETY: given one line above, with this layout and all bytes written.
        let taken =
            unsafe { Block::take(start, layout) }.map_err(|error| failed("memory", error))?;
        for block in [ours, taken] {
            next.send((mark, block))
                .map_err(|_| "nobody takes blocks")?;
        }
    }
    Ok(())
}

fn closures() -> Result<(), String> {
    let started = Instant::now();
    let order = Arc::new(Mutex::new(Vec::with_capacity(CLOSURES)));
    for number in 0..CLOSURES {
        let order = Arc::clone(&order);
        post(move || {
            let mut order = order.lock().unwrap_or_else(PoisonError::into_inner);
            order.push((number, is_interface_thread()));
        })
        .map_err(|error| failed("interface thread", error))?;
    }
    // Behind all others, so they have run when it has.
    let has_memory = run(PATIENCE, || Block::copy_of(b"from the interface thread"))
        .map_err(|error| failed("interface thread", error))?;
    let block = has_memory.map_err(|error| failed("memory", error))?;
    if block.bytes() != b"from the interface thread" {
        return Err("a block of the interface thread was changed".into());
    }
    let order = order.lock().unwrap_or_else(PoisonError::into_inner);
    let in_order = order.iter().enumerate();
    let in_order = in_order.take_while(|(place, found)| **found == (*place, true));
    let count = in_order.count();
    note(|report| {
        report.closures = count;
        report.closures_ms = Some(started.elapsed().as_millis());
    });
    if count == CLOSURES && order.len() == CLOSURES {
        Ok(())
    } else {
        Err(format!("{count} of {} ran in order", order.len()))
    }
}

fn keep_waiting() -> Result<(), String> {
    for _ in 0..WAITING {
        wait_again().map_err(|error| failed("waiting work", error))?;
    }
    note(|report| report.waiting = WAITING);
    Ok(())
}

/// Each piece asks for the next. When the client ends, that is refused, and what waits is dropped.
fn wait_again() -> Result<(), NotRun> {
    post(|| {
        thread::sleep(PIECE);
        let _ = wait_again();
    })
}

fn frames() -> Result<(), String> {
    let before = frame::refreshes();
    let asked = Instant::now();
    if request_frame() == Frame::Next {
        note(|report| report.frame = Some("next"));
        return Ok(());
    }
    note(|report| report.frame = Some("asked"));
    if !frame::wait_for_more_than(before, PATIENCE) {
        return Err("the client changed nothing after the request for a frame".into());
    }
    note(|report| report.frame_ms = Some(asked.elapsed().as_millis()));
    Ok(())
}
