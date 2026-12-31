//! A function of a system library on macOS, hooked through the public interface.
//!
//! macOS lets a process change its private copy of such a page, but the libraries fill gigabytes
//! without a free page, so a trampoline is out of reach for nearly all of them. The hook then has
//! to be refused without a trace. Which of the two happens depends on where macOS put the library.

use std::ffi::{CStr, c_char};
use std::sync::OnceLock;

use lyracord_hook::{Function, Hook, HookError};

use crate::fixtures;
use crate::native::load;
use crate::{abort_on_unwind, target};

type Version = extern "C" fn() -> *const c_char;

static HOOK: OnceLock<Hook<Version>> = OnceLock::new();

extern "C" fn detour() -> *const c_char {
    let hook = HOOK.get().expect("the hook is installed");
    let original = abort_on_unwind(|| (hook.original())());
    // SAFETY: zlibVersion returns a static string of at least two characters.
    unsafe { original.add(1) }
}

fn text(function: impl Fn() -> *const c_char) -> String {
    // SAFETY: zlibVersion and the detour return a static NUL-terminated string.
    unsafe { CStr::from_ptr(function()) }
        .to_string_lossy()
        .into_owned()
}

#[test]
fn system_function_is_hooked_or_refused_for_lack_of_near_memory_without_a_trace() {
    let _code = fixtures::lock();
    let libz = std::path::Path::new("/usr/lib/libz.1.dylib");
    let address = load(libz, c"zlibVersion");
    let neighbour = load(libz, c"zlibCompileFlags");
    // SAFETY: both have these signatures in zlib.h.
    let (version, neighbour) = unsafe {
        (
            Version::from_address(address),
            <extern "C" fn() -> u64>::from_address(neighbour),
        )
    };
    let (plain, flags) = (text(version), neighbour());
    // adrp, add, ret: the whole function, as the bytes say.
    let len = 12;
    let before = fixtures::code(address, len);
    assert_eq!(before[8..], 0xd65f_03c0_u32.to_le_bytes(), "it ends in ret");
    // SAFETY: only this test uses libz, nothing jumps into the middle of this three-word function,
    // and its page holds none of the code the engine runs.
    match unsafe { Hook::install(target(version, len), detour as Version) } {
        Ok(hook) => {
            println!("SYSTEM FUNCTION: hooked");
            assert!(HOOK.set(hook).is_ok(), "one hook");
            let original = HOOK.get().expect("just set").original();
            assert_eq!(text(version), plain[1..], "through the detour");
            assert_eq!(text(original), plain, "through the original");
            assert_eq!(neighbour(), flags, "another function on the page");
        }
        Err(error) => {
            println!("SYSTEM FUNCTION: refused, {error}");
            assert_eq!(error, HookError::NoNearMemory);
            assert_eq!(fixtures::code(address, len), before, "no byte changed");
            assert_eq!(text(version), plain, "it still runs");
            assert_eq!(neighbour(), flags, "another function on the page");
        }
    }
}
