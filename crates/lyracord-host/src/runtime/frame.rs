use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use lyracord_hook::{Hook, abort_on_unwind};

use crate::contain::contain;
use crate::gate::is_closed;
use crate::{Located, Refusal};

/// The app and an effect, which it moves into the app's list.
type QueueEffect = unsafe extern "C" fn(*mut c_void, *mut c_void);
/// The app.
type RefreshWindows = unsafe extern "C-unwind" fn(*mut c_void);

static REFRESH: OnceLock<(Hook<QueueEffect>, RefreshWindows)> = OnceLock::new();
static IS_ASKED: AtomicBool = AtomicBool::new(false);
/// How often everything was marked to be drawn again.
static REFRESHED: Mutex<u64> = Mutex::new(0);
static HAS_REFRESHED: Condvar = Condvar::new();

/// What comes of [`request_frame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// With the client's next change of its interface, everything is drawn again.
    Asked,
    /// There is no way to ask. What changed shows with the next frame that the client draws by itself,
    /// and where it draws only a part, only in that part.
    Next,
}

/// # Safety
/// As for [`super::install`].
pub(super) unsafe fn install(located: &Located) -> Result<(), Refusal> {
    let refresh = located
        .address("refresh-windows")
        .ok_or(Refusal::NoFunction("refresh-windows"))?;
    // SAFETY: the signatures were proven on the pinned builds. The detour calls the original through the
    // guard and contains its own code.
    let refresh = unsafe {
        let refresh = std::mem::transmute::<usize, RefreshWindows>(refresh);
        (
            located.hook("queue-effect", queue_effect as QueueEffect)?,
            refresh,
        )
    };
    REFRESH.set(refresh).map_err(|_| Refusal::Twice)
}

/// Asks the client to draw everything again. The thread does not matter, and asking twice before the frame
/// gives one frame.
///
/// It is not for animations: each request marks every window to be drawn as a whole, and when the frame comes is up
/// to the client.
///
/// Only the client's own code may change its app, so the request waits for the next time that code
/// runs and changes something. An open client does so all the time.
pub fn request_frame() -> Frame {
    if REFRESH.get().is_none() || is_closed() {
        return Frame::Next;
    }
    IS_ASKED.store(true, Ordering::Release);
    Frame::Asked
}

/// # Safety
/// The client calls it on the interface thread, with what [`QueueEffect`] says.
unsafe extern "C" fn queue_effect(app: *mut c_void, effect: *mut c_void) {
    let Some((hook, refresh)) = REFRESH.get() else {
        // It is set in the constructor, before the client's own code runs.
        std::process::abort();
    };
    // Called for every change, so it costs nothing but a look most of the time.
    if IS_ASKED.load(Ordering::Relaxed) && IS_ASKED.swap(false, Ordering::AcqRel) && !is_closed() {
        // SAFETY: the caller may change the app right now, and this adds to the same list as the original.
        abort_on_unwind(|| unsafe { refresh(app) });
        contain(|| {
            *REFRESHED.lock().unwrap_or_else(PoisonError::into_inner) += 1;
            HAS_REFRESHED.notify_all();
        });
    }
    // SAFETY: the arguments of the client, unchanged.
    abort_on_unwind(|| unsafe { (hook.original())(app, effect) });
}

pub(super) fn refreshes() -> u64 {
    *REFRESHED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Waits until there were more than this many. False when there were not in this time.
pub(super) fn wait_for_more_than(count: u64, longest: Duration) -> bool {
    let refreshed = REFRESHED.lock().unwrap_or_else(PoisonError::into_inner);
    let waited = HAS_REFRESHED.wait_timeout_while(refreshed, longest, |now| *now <= count);
    !waited.unwrap_or_else(PoisonError::into_inner).1.timed_out()
}
