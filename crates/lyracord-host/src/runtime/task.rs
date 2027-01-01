//! The way to the interface thread on Linux: a task of the client's own kind, given to its dispatcher.
//!
//! The dispatcher puts a task in a queue and wakes the event loop, which runs the tasks in order between
//! two events. A task is a pointer to memory that starts with a table of methods, and the loop uses
//! nothing but that start, described at [`Task`]. So Lyracord makes its own, with its own methods.
//!
//! Only the client has the dispatcher. So the first function that gets it is hooked, a constructor
//! that runs once at the start, and a share of the dispatcher is kept. All work then goes through the client's own
//! function, which is not hooked.

use std::ffi::c_void;
use std::mem::offset_of;
use std::ptr;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicPtr, AtomicUsize, Ordering};

use lyracord_hook::{Hook, abort_on_unwind};

use super::thread::{NotRun, Work};
use crate::contain::contain;
use crate::gate::is_closed;
use crate::{Located, Refusal};

/// The dispatcher, a task, and how urgent it is.
pub(super) type Post = unsafe extern "C-unwind" fn(*const c_void, *mut Task, u8);
/// Where the result goes, the shared dispatcher, and its table of methods. Returns the first.
type HandOver = unsafe extern "C" fn(*mut c_void, *const AtomicUsize, usize) -> *mut c_void;

/// The client has four levels: 0 is refused for tasks, 1 is high, 3 is low.
const NORMAL: u8 = 2;

/// What a shared object starts with: the number of its owners and of those that only know it.
const COUNTS: usize = 16;

static POST: OnceLock<Post> = OnceLock::new();
static HAND_OVER: OnceLock<(Hook<HandOver>, usize)> = OnceLock::new();
/// The object behind its counts; null until the client has made it.
static DISPATCHER: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
/// The thread that made it, which is the one of the interface.
static THREAD: AtomicI32 = AtomicI32::new(0);

/// # Safety
/// As for [`super::install`].
pub(super) unsafe fn install(located: &Located) -> Result<(), Refusal> {
    let address = |name| located.address(name).ok_or(Refusal::NoFunction(name));
    let (post, methods) = (address("post")?, address("methods")?);
    // SAFETY: the signatures were proven on the pinned build. The detour calls the original through the
    // guard and contains its own code.
    let (post, hook) = unsafe {
        (
            std::mem::transmute::<usize, Post>(post),
            located.hook("hand-over", hand_over as HandOver)?,
        )
    };
    HAND_OVER.set((hook, methods)).map_err(|_| Refusal::Twice)?;
    POST.set(post).map_err(|_| Refusal::Twice)
}

/// # Safety
/// The client calls it, with what [`HandOver`] says.
unsafe extern "C" fn hand_over(
    result: *mut c_void,
    shared: *const AtomicUsize,
    methods: usize,
) -> *mut c_void {
    let Some((hook, expected)) = HAND_OVER.get() else {
        // It is set in the constructor, before the client's own code runs.
        std::process::abort();
    };
    if methods == *expected && !is_closed() {
        // SAFETY: the table of methods says that this is the shared dispatcher, and the caller owns a share.
        unsafe { keep(shared) };
    }
    // SAFETY: the arguments of the client, unchanged.
    abort_on_unwind(|| unsafe { (hook.original())(result, shared, methods) })
}

/// Keeps a share of the dispatcher for as long as the process lives. When the client makes another one,
/// that one counts from then on.
///
/// # Safety
/// The dispatcher starts with its counts, has an owner, and was made on this thread.
pub(super) unsafe fn keep(shared: *const AtomicUsize) {
    // SAFETY: as the caller says.
    unsafe {
        (*shared).fetch_add(1, Ordering::Relaxed);
        THREAD.store(libc::gettid(), Ordering::Relaxed);
        DISPATCHER.store(shared.byte_add(COUNTS).cast_mut().cast(), Ordering::Release);
    }
}

pub(super) fn is_ready() -> bool {
    !DISPATCHER.load(Ordering::Acquire).is_null()
}

pub(super) fn is_here() -> bool {
    // SAFETY: only asks.
    is_ready() && THREAD.load(Ordering::Relaxed) == unsafe { libc::gettid() }
}

pub(super) fn send(work: Work) -> Result<(), NotRun> {
    let post = POST.get().ok_or(NotRun::Missing)?;
    let dispatcher = DISPATCHER.load(Ordering::Acquire);
    if dispatcher.is_null() {
        return Err(NotRun::TooEarly);
    }
    let task = Box::into_raw(Box::new(Task::new(work)));
    // SAFETY: the dispatcher is alive, because a share of it is kept, and takes tasks from any thread. It owns
    // the task now. When its event loop has ended, it forgets the task, which is then lost like the client's.
    abort_on_unwind(|| unsafe { post(dispatcher, task, NORMAL) });
    Ok(())
}

/// The start of a task as the client reads it. Measured on the pinned build, in the code that queues, runs and
/// drops tasks: the client's library for tasks promises no layout.
#[repr(C)]
pub(super) struct Task {
    pub methods: &'static Methods,
    /// Flags, and in the higher bits the number of owners.
    pub state: AtomicUsize,
    /// Somebody who waits for the result. Read only when the flag for it is set.
    waiting: [usize; 2],
    hands_panics_on: bool,
    /// Where the task was made, for the client's own times.
    place: &'static Place,
    /// When, by the clock that never goes back.
    seconds: i64,
    nanoseconds: u32,
    /// The client knows nothing of the rest.
    work: Option<Work>,
}

const _: () = assert!(
    offset_of!(Task, state) == 0x08
        && offset_of!(Task, waiting) == 0x10
        && offset_of!(Task, hands_panics_on) == 0x20
        && offset_of!(Task, place) == 0x28
        && offset_of!(Task, seconds) == 0x30
        && offset_of!(Task, nanoseconds) == 0x38
);

#[repr(C)]
pub(super) struct Methods {
    /// Queues the task again, and reads its result. Only its other owners do, and it has none.
    others: [extern "C" fn(); 2],
    /// Drops the work of a task that will not run.
    pub cancel: unsafe extern "C" fn(*mut Task),
    /// Frees a task that did not run, after its work.
    pub destroy: unsafe extern "C" fn(*mut Task),
    /// Runs the work and frees the task. True when it wants to run again at once.
    pub run: unsafe extern "C" fn(*mut Task) -> bool,
    /// Handed to `cancel`.
    size: usize,
}

const _: () = assert!(offset_of!(Methods, run) == 0x20 && offset_of!(Methods, size) == 0x28);

static METHODS: Methods = Methods {
    others: [nobody_calls_this; 2],
    cancel,
    destroy,
    run,
    size: 0,
};

/// A place in source code as the client stores it. Its reports may name it, so it names Lyracord.
#[repr(C)]
struct Place {
    file: &'static u8,
    length: usize,
    line: u32,
    column: u32,
}

const FILE: &str = concat!("lyracord-host/src/runtime/task.rs", "\0");

static PLACE: Place = Place {
    file: &FILE.as_bytes()[0],
    length: FILE.len() - 1,
    line: line!(),
    column: column!(),
};

/// Queued, and one owner: the queue.
const QUEUED: usize = 0x100 | 1;

impl Task {
    fn new(work: Work) -> Self {
        let mut now = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: the time is written to a valid place.
        unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut now) };
        Self {
            methods: &METHODS,
            state: AtomicUsize::new(QUEUED),
            waiting: [0; 2],
            hands_panics_on: false,
            place: &PLACE,
            seconds: now.tv_sec,
            nanoseconds: u32::try_from(now.tv_nsec).unwrap_or(0),
            work: Some(work),
        }
    }
}

extern "C" fn nobody_calls_this() {
    std::process::abort();
}

unsafe extern "C" fn run(task: *mut Task) -> bool {
    // SAFETY: `send` made the task, and the client runs it once and does not use it afterwards.
    let task = unsafe { Box::from_raw(task) };
    contain(move || {
        let work = task.work;
        if let (Some(work), false) = (work, is_closed()) {
            work();
        }
    });
    false
}

unsafe extern "C" fn cancel(task: *mut Task) {
    // SAFETY: the task is alive, and nobody else uses its work.
    let work = unsafe { (*task).work.take() };
    contain(move || drop(work));
}

unsafe extern "C" fn destroy(task: *mut Task) {
    // SAFETY: the last thing the client does with a task that it does not run.
    drop(unsafe { Box::from_raw(task) });
}

/// For tests, in the place of [`install`].
#[cfg(test)]
pub(super) fn use_post(post: Post) -> bool {
    POST.set(post).is_ok()
}

/// For tests: as before the client has made its dispatcher.
#[cfg(test)]
pub(super) fn forget_dispatcher() {
    DISPATCHER.store(ptr::null_mut(), Ordering::Release);
}
