/// Aborts the process when it is dropped, which only an unwind through its frame does.
struct AbortOnDrop;

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        std::process::abort();
    }
}

/// Runs `call` and returns its result; aborts the process when `call` unwinds instead.
///
/// Every detour calls the original through this function:
///
/// ```
/// use std::sync::OnceLock;
///
/// use lyracord_hook::{Hook, abort_on_unwind};
///
/// static HOOK: OnceLock<Hook<extern "C" fn(u64) -> u64>> = OnceLock::new();
///
/// extern "C" fn detour(x: u64) -> u64 {
///     let hook = HOOK.get().expect("the hook is installed");
///     abort_on_unwind(|| (hook.original())(x)) + 1
/// }
/// ```
///
/// It stops a panic of any copy of the standard library and a C++ exception before they reach the
/// end of the `extern "C"` detour, where only a panic of the detour's own standard library is
/// defined. What `call` calls must have an unwinding ABI, as [`Hook::original`] has: an unwind out
/// of an `extern "C"` function pointer is undefined behavior before it gets here.
///
/// [`Hook::original`]: crate::Hook::original
pub fn abort_on_unwind<R>(call: impl FnOnce() -> R) -> R {
    let guard = AbortOnDrop;
    let result = call();
    std::mem::forget(guard);
    result
}
