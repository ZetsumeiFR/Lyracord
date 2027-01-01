//! Tells the user why there is no client. Started by macOS, a program has no terminal, and this one shows nothing else.

use std::ffi::c_void;
use std::ptr;

use lyracord_guard::BACKGROUND;

use crate::cf::{Cf, Raw};

const TITLE: &str = "Discord was not started";

unsafe extern "C" {
    fn CFUserNotificationDisplayNotice(
        timeout: f64,
        flags: usize,
        icon: *const c_void,
        sound: *const c_void,
        localization: *const c_void,
        header: Raw,
        message: Raw,
        button: *const c_void,
    ) -> i32;
}

/// A small window of the system's, which stays when this process ends. Nothing waits for an answer.
pub fn show(reason: &str) {
    let text = format!(
        "{reason}. A newer Lyracord may help. A regular Discord on this Mac is not affected."
    );
    if std::env::var_os(BACKGROUND).is_some() {
        eprintln!("notice: {TITLE}. {text}");
        return;
    }
    const NOTE: usize = 1;
    if let (Some(title), Some(text)) = (Cf::text(TITLE), Cf::text(&text)) {
        // SAFETY: both texts are valid during the call, and the rest may be nothing. Without a timeout the window stays
        // until the user closes it. If macOS does not show it, there is no other way to tell.
        unsafe {
            CFUserNotificationDisplayNotice(
                0.0,
                NOTE,
                ptr::null(),
                ptr::null(),
                ptr::null(),
                title.raw(),
                text.raw(),
                ptr::null(),
            )
        };
    }
}
