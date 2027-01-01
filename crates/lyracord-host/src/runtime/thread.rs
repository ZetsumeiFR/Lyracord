use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use thiserror::Error;

use crate::contain::contain;
use crate::gate::is_closed;

#[cfg(target_os = "linux")]
use super::task as system;
#[cfg(target_os = "macos")]
use main_queue as system;

pub(super) use system::install;
pub(super) type Work = Box<dyn FnOnce() + Send>;

/// Why work for the interface thread was not done.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum NotRun {
    #[error("the way to the client's interface thread was not found")]
    Missing,
    #[error("the client has not started its interface yet")]
    TooEarly,
    #[error("the client ends")]
    Ending,
    /// It never will run.
    #[error("the interface thread was busy for too long")]
    Late,
    /// It began in time. Its result is lost.
    #[error("the work on the interface thread takes too long")]
    Unfinished,
    #[error("Lyracord's code on the interface thread failed")]
    Failed,
}

/// Whether this is the thread of the client's interface. False as long as the client has none.
pub fn is_interface_thread() -> bool {
    system::is_here()
}

/// Whether work can be posted.
pub(super) fn is_ready() -> bool {
    system::is_ready()
}

/// Runs work on the interface thread, later, in the order of the calls. Nobody hears about a panic in it
/// but the log.
///
/// # Errors
/// [`NotRun::Missing`], [`NotRun::TooEarly`] and [`NotRun::Ending`]. Without an error the work runs unless the
/// client ends before.
pub fn post(work: impl FnOnce() + Send + 'static) -> Result<(), NotRun> {
    if is_closed() {
        return Err(NotRun::Ending);
    }
    system::send(Box::new(work))
}

/// Runs work on the interface thread and waits for its result, at most for this long. On the interface thread
/// itself it runs at once, because waiting there would wait for ever. When the client ends, both are refused like
/// [`post`]: its interface is being taken apart.
///
/// # Errors
/// [`NotRun`]. After [`NotRun::Late`] the work is not run later either.
pub fn run<T: Send + 'static>(
    longest: Duration,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, NotRun> {
    if is_closed() {
        return Err(NotRun::Ending);
    }
    if is_interface_thread() {
        return contain(work).ok_or(NotRun::Failed);
    }
    let answer = Arc::new(Answer::new(Phase::Waiting));
    let ticket = Ticket(Arc::clone(&answer));
    post(move || {
        if ticket.0.change(|phase| {
            let is_wanted = matches!(phase, Phase::Waiting);
            if is_wanted {
                *phase = Phase::Running;
            }
            is_wanted
        }) {
            let result = contain(work);
            ticket.0.change(|phase| *phase = Phase::Done(result));
        }
    })?;
    answer.wait(longest)
}

pub(super) enum Phase<T> {
    Waiting,
    Running,
    /// Nothing after a panic.
    Done(Option<T>),
    /// Nobody waits any more.
    Abandoned,
    /// The client dropped the work.
    Dropped,
}

pub(super) struct Answer<T> {
    phase: Mutex<Phase<T>>,
    changed: Condvar,
}

impl<T> Answer<T> {
    pub fn new(phase: Phase<T>) -> Self {
        Self {
            phase: Mutex::new(phase),
            changed: Condvar::new(),
        }
    }

    fn phase(&self) -> MutexGuard<'_, Phase<T>> {
        self.phase.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<R>(&self, change: impl FnOnce(&mut Phase<T>) -> R) -> R {
        let result = change(&mut self.phase());
        self.changed.notify_all();
        result
    }

    pub fn wait(&self, longest: Duration) -> Result<T, NotRun> {
        let is_open = |phase: &mut Phase<T>| matches!(phase, Phase::Waiting | Phase::Running);
        let (mut phase, _) = self
            .changed
            .wait_timeout_while(self.phase(), longest, is_open)
            .unwrap_or_else(PoisonError::into_inner);
        match std::mem::replace(&mut *phase, Phase::Abandoned) {
            Phase::Waiting => Err(NotRun::Late),
            Phase::Running => Err(NotRun::Unfinished),
            Phase::Done(result) => result.ok_or(NotRun::Failed),
            Phase::Abandoned | Phase::Dropped => Err(NotRun::Ending),
        }
    }
}

/// The side of the work. It tells when the work is dropped without having run.
struct Ticket<T>(Arc<Answer<T>>);

impl<T> Drop for Ticket<T> {
    fn drop(&mut self) {
        self.0.change(|phase| {
            if matches!(phase, Phase::Waiting) {
                *phase = Phase::Dropped;
            }
        });
    }
}

/// On macOS the interface thread is the main thread, and the client's dispatcher gives its tasks to the
/// system's queue for it. So does Lyracord, without the client's code.
#[cfg(target_os = "macos")]
mod main_queue {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::{NotRun, Work, contain, is_closed};
    use crate::{Located, Refusal};

    unsafe extern "C" {
        #[link_name = "_dispatch_main_q"]
        static MAIN_QUEUE: c_void;
        fn dispatch_async_f(
            queue: *const c_void,
            context: *mut c_void,
            work: extern "C" fn(*mut c_void),
        );
    }

    /// The locator has proven that the client uses this queue.
    static IS_PROVEN: AtomicBool = AtomicBool::new(false);

    /// # Safety
    /// As for [`crate::runtime::install`].
    pub(in crate::runtime) unsafe fn install(_: &Located) -> Result<(), Refusal> {
        IS_PROVEN.store(true, Ordering::Release);
        Ok(())
    }

    pub(super) fn is_ready() -> bool {
        IS_PROVEN.load(Ordering::Acquire)
    }

    pub(super) fn is_here() -> bool {
        // SAFETY: only asks.
        is_ready() && unsafe { libc::pthread_main_np() } == 1
    }

    pub(super) fn send(work: Work) -> Result<(), NotRun> {
        if !is_ready() {
            return Err(NotRun::Missing);
        }
        let context = Box::into_raw(Box::new(work)).cast();
        // SAFETY: the system's queue lives as long as the process and runs the function once.
        unsafe { dispatch_async_f(&raw const MAIN_QUEUE, context, perform) };
        Ok(())
    }

    extern "C" fn perform(context: *mut c_void) {
        // SAFETY: `send` made it, and the system gives it back once.
        let work = unsafe { Box::from_raw(context.cast::<Work>()) };
        contain(move || {
            if !is_closed() {
                work();
            }
        });
    }
}
