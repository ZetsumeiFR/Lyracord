//! The user, from the system's own record. `HOME` can be anything, and in the client it is another folder.

use std::ffi::{CStr, OsStr, c_int};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;

pub fn home() -> Option<PathBuf> {
    let mut texts = vec![0; 16 * 1024];
    let mut found: *mut libc::passwd = ptr::null_mut();
    // SAFETY: every place is valid and has the size that is passed, and an all-zero `passwd` is valid. The
    // texts live until the path is made.
    let home = unsafe {
        let mut user: libc::passwd = std::mem::zeroed();
        let failed = libc::getpwuid_r(
            libc::getuid(),
            &raw mut user,
            texts.as_mut_ptr(),
            texts.len(),
            &raw mut found,
        );
        if failed != 0 || found.is_null() || user.pw_dir.is_null() {
            return None;
        }
        CStr::from_ptr(user.pw_dir)
    };
    Some(PathBuf::from(OsStr::from_bytes(home.to_bytes())))
}

/// One of the folders that the system makes for each user, such as `_CS_DARWIN_USER_TEMP_DIR`.
pub fn folder(which: c_int) -> Option<PathBuf> {
    let mut text = vec![0_u8; 1024];
    // SAFETY: the place has the size that is passed.
    let length = unsafe { libc::confstr(which, text.as_mut_ptr().cast(), text.len()) };
    let length = length
        .checked_sub(1)
        .filter(|length| *length < text.len())?;
    text.truncate(length);
    Some(PathBuf::from(OsStr::from_bytes(&text)))
}
