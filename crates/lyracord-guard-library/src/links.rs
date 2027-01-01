//! Who opens the links of Discord.
//!
//! The client can ask macOS to make it the program for `discord://` links. In the copy that would take them away from a
//! regular Discord without a word, so the answer is an error, and the user's choice stays as it is.

use std::ffi::{c_char, c_void};
use std::ptr;

use crate::cf::{Cf, Raw};

type Call = unsafe extern "C" fn(Raw, Raw, Raw, Raw, *const Block);

unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Raw;
    fn sel_registerName(name: *const c_char) -> Raw;
    fn class_getInstanceMethod(class: Raw, name: Raw) -> *mut c_void;
    fn method_setImplementation(method: *mut c_void, by: Call) -> *const c_void;
    fn CFErrorCreate(allocator: Raw, domain: Raw, code: isize, more: Raw) -> Raw;
}

#[link(name = "objc")]
unsafe extern "C" {}

/// How a function that macOS calls back lies in memory, up to the part that is needed.
#[repr(C)]
struct Block {
    class: Raw,
    flags: i32,
    reserved: i32,
    call: unsafe extern "C" fn(*const Block, Raw),
}

/// Before the client's code runs. Where macOS has no such request any more, there is nothing to refuse.
pub fn keep() {
    // SAFETY: the names are texts, and the function has the type that the method is documented with.
    unsafe {
        let class = objc_getClass(c"NSWorkspace".as_ptr());
        if class.is_null() {
            return;
        }
        let name = sel_registerName(
            c"setDefaultApplicationAtURL:toOpenURLsWithScheme:completionHandler:".as_ptr(),
        );
        let method = class_getInstanceMethod(class, name);
        if !method.is_null() {
            method_setImplementation(method, refuse);
        }
    }
}

unsafe extern "C" fn refuse(_: Raw, _: Raw, _: Raw, _: Raw, answer: *const Block) {
    // SAFETY: the caller gives a valid function or nothing. The error lives until the call is done.
    unsafe {
        let domain = Cf::text("dev.lyracord.phoenix");
        let domain = domain.as_ref().map_or(ptr::null(), Cf::raw);
        let error = Cf::own(CFErrorCreate(ptr::null(), domain, 1, ptr::null()));
        if let (Some(answer), Some(error)) = (answer.as_ref(), error) {
            (answer.call)(answer, error.raw());
        }
    }
}
