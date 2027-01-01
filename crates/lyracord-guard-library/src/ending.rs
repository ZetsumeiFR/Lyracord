//! In the place of `_exit`.

use std::ffi::{c_int, c_void};
use std::ptr;
use std::sync::atomic::{AtomicPtr, Ordering};

type AtEnd = extern "C" fn(c_int);

static AT_END: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());

replace! {
    EXIT: unsafe extern "C" fn(c_int) -> ! = leave => libc::_exit;
}

/// For Lyracord's library: this function is called before `_exit`, also in a signal handler.
#[unsafe(no_mangle)]
extern "C" fn lyracord_guard_at_end(call: AtEnd) {
    AT_END.store(call as *mut c_void, Ordering::Release);
}

unsafe extern "C" fn leave(code: c_int) -> ! {
    let call = AT_END.load(Ordering::Acquire);
    if !call.is_null() {
        // SAFETY: only `lyracord_guard_at_end` writes here, and it takes such a function.
        let call = unsafe { std::mem::transmute::<*mut c_void, AtEnd>(call) };
        call(code);
    }
    // SAFETY: as the caller asked.
    unsafe { libc::_exit(code) }
}
