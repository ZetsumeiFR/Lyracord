//! The way out of our sandbox for a helper of the web framework, which sets up one of its own. See
//! `lyracord_guard::apart`.

use std::ffi::{CStr, CString, c_char};
use std::fs;
use std::os::unix::ffi::OsStringExt;
use std::path::Path;

use lyracord_guard::TASK;
use lyracord_guard::apart::{HELPER, SWITCH};

/// Whether the arguments are for a helper that sets up its own. Takes no memory.
///
/// # Safety
/// `arguments` is a list of texts that ends with nothing, or nothing.
pub unsafe fn has_own_sandbox(arguments: *const *mut c_char) -> bool {
    if arguments.is_null() {
        return false;
    }
    let mut next = arguments;
    // SAFETY: the list is read up to its end.
    unsafe {
        while !(*next).is_null() {
            if CStr::from_ptr(*next)
                .to_bytes()
                .starts_with(SWITCH.as_bytes())
            {
                return true;
            }
            next = next.add(1);
        }
    }
    false
}

/// Turns this process into the helper that was asked for. It keeps its number, its arguments and what it has open. Only
/// returns when that is not possible.
pub fn turn_into_helper(package: &Path) {
    let Some(helper) = std::env::var_os(HELPER) else {
        return;
    };
    let is_ours = fs::canonicalize(&helper)
        .is_ok_and(|helper| helper.starts_with(package.join("Contents/Frameworks")));
    // SAFETY: the system made the list and nobody has changed it yet.
    let arguments = unsafe { (*libc::_NSGetArgv()).cast_const() };
    // SAFETY: as above.
    if !is_ours || !unsafe { has_own_sandbox(arguments) } {
        return;
    }
    let Ok(helper) = CString::new(helper.into_vec()) else {
        return;
    };
    for name in [TASK, HELPER] {
        // SAFETY: no other thread exists yet.
        unsafe { std::env::remove_var(name) };
    }
    // SAFETY: all texts are valid. Files that were opened for the helper stay open.
    unsafe { libc::execv(helper.as_ptr(), arguments.cast()) };
}

/// The entry of the environment that names the helper.
pub fn entry(file: &CStr) -> Option<CString> {
    let bytes = [HELPER.as_bytes(), b"=", file.to_bytes()].concat();
    CString::new(bytes).ok()
}
