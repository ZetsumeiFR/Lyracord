//! The client's allocator, its dispatcher with an event loop, and its list of changes, in the form that
//! `lyracord_host::runtime` uses them. The texts are for the locators of the stand-in library.

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::VecDeque;
use std::ffi::c_void;
use std::hint::black_box;
use std::ptr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

static ALLOCATE: [u8; 28] = *b"stand-in: how memory is made";
static RELEASE: [u8; 29] = *b"stand-in: how memory is freed";
static REFRESH: [u8; 31] = *b"stand-in: how all is drawn anew";
static POST: [u8; 27] = *b"stand-in: how work is given";

/// Bytes that the allocator gave and did not get back.
static IN_USE: AtomicUsize = AtomicUsize::new(0);
static REFRESHES: AtomicU64 = AtomicU64::new(0);
/// Changes that the client made, and those that its own function was called for.
static CHANGES: AtomicU64 = AtomicU64::new(0);
static QUEUED: AtomicU64 = AtomicU64::new(0);

#[inline(never)]
pub unsafe extern "C" fn allocate(size: usize, align: usize) -> *mut u8 {
    black_box(&ALLOCATE);
    IN_USE.fetch_add(size, Ordering::Relaxed);
    // SAFETY: as the caller says.
    unsafe { System.alloc(Layout::from_size_align(size, align).unwrap()) }
}

#[inline(never)]
pub unsafe extern "C" fn release(start: *mut u8, size: usize, align: usize) {
    black_box(&RELEASE);
    IN_USE.fetch_sub(size, Ordering::Relaxed);
    // SAFETY: as the caller says.
    unsafe { System.dealloc(start, Layout::from_size_align(size, align).unwrap()) }
}

/// A list of methods that is known by the text behind it.
#[repr(C)]
struct Methods {
    text: [u8; 32],
}

static METHODS: Methods = Methods {
    text: *b"stand-in: the dispatcher methods",
};

/// The counts of a shared object, and what is shared.
#[repr(C)]
struct Shared {
    counts: [AtomicUsize; 2],
    queue: Mutex<VecDeque<usize>>,
}

static SHARED: Shared = Shared::new();

/// Something else that the client hands to the same function, with other methods.
static OTHER_METHODS: Methods = Methods {
    text: *b"stand-in: methods of other kinds",
};
static OTHER: Shared = Shared::new();

impl Shared {
    const fn new() -> Self {
        Self {
            counts: [const { AtomicUsize::new(1) }; 2],
            queue: Mutex::new(VecDeque::new()),
        }
    }
}

/// The start of a task: its methods, of which the fifth runs it.
#[repr(C)]
struct Task {
    methods: &'static [unsafe extern "C" fn(*mut Task) -> bool; 5],
}

#[inline(never)]
pub unsafe extern "C" fn post(queue: *const c_void, task: *mut c_void, urgency: u8) {
    black_box(&POST);
    assert!((1..=3).contains(&urgency));
    // SAFETY: the library gives back what it got, which is the queue behind the counts.
    let queue = unsafe { &*queue.cast::<Mutex<VecDeque<usize>>>() };
    queue.lock().unwrap().push_back(task.expose_provenance());
}

#[inline(never)]
pub unsafe extern "C" fn refresh(app: *mut c_void) {
    black_box(&REFRESH);
    assert_eq!(app.addr(), APP);
    REFRESHES.fetch_add(1, Ordering::Relaxed);
}

/// An address that only has to arrive.
const APP: usize = 0x1000;

unsafe extern "C" {
    /// Written in assembly, far from other code, so that they can be hooked. See `found`.
    #[link_name = "stand_in_hand_over"]
    fn hand_over(result: *mut c_void, shared: *const c_void, methods: *const c_void)
    -> *mut c_void;
    #[link_name = "stand_in_change"]
    fn change(app: *mut c_void, effect: *mut c_void);
}

#[unsafe(no_mangle)]
unsafe extern "C" fn stand_in_hand_over_rest(
    result: *mut c_void,
    shared: *const c_void,
    _: *const c_void,
) -> *mut c_void {
    let known = [&raw const SHARED, &raw const OTHER];
    assert!(known.iter().any(|known| known.cast() == shared));
    result
}

#[unsafe(no_mangle)]
unsafe extern "C" fn stand_in_change_rest(app: *mut c_void, effect: *mut c_void) {
    assert_eq!((app.addr(), effect.addr()), (APP, 2 * APP));
    QUEUED.fetch_add(1, Ordering::Relaxed);
}

/// Makes the dispatcher, as the client does when its interface starts.
pub fn open() {
    // Used here, so that they are in the program although only the library calls them.
    black_box([allocate as *const c_void, release as *const c_void]);
    black_box([post as *const c_void, refresh as *const c_void]);
    for (shared, methods) in [(&SHARED, &METHODS), (&OTHER, &OTHER_METHODS)] {
        let mut result = 0_u64;
        let result = (&raw mut result).cast::<c_void>();
        // SAFETY: as the functions above take it.
        let returned = unsafe {
            hand_over(
                result,
                ptr::from_ref(shared).cast(),
                ptr::from_ref(methods).cast(),
            )
        };
        assert_eq!(returned, result);
    }
    let owners = OTHER.counts[0].load(Ordering::Relaxed);
    assert_eq!(owners, 1, "only the dispatcher is kept");
}

/// One round of the event loop: what waits is run, and where there was something, the interface changes.
pub fn turn() {
    let waiting = std::mem::take(&mut *SHARED.queue.lock().unwrap());
    for task in waiting {
        let task: *mut Task = std::ptr::with_exposed_provenance_mut(task);
        // SAFETY: the library gave the task, and it runs once.
        unsafe { ((*task).methods[4])(task) };
    }
    if SHARED.counts[0].load(Ordering::Relaxed) > 1 {
        let address = std::ptr::without_provenance_mut;
        // SAFETY: nothing is at these addresses, and nothing is read from them.
        unsafe { change(address(APP), address(2 * APP)) };
        // The library stands in between, and the client's own function still has to run each time, once.
        let changes = CHANGES.fetch_add(1, Ordering::Relaxed) + 1;
        assert_eq!(QUEUED.load(Ordering::Relaxed), changes);
    }
}

pub fn state() -> String {
    format!(
        "{} bytes in use, {} refreshes",
        IN_USE.load(Ordering::Relaxed),
        REFRESHES.load(Ordering::Relaxed)
    )
}
