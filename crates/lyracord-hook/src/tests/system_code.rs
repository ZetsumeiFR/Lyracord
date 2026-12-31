//! Code of system libraries on macOS. The kernel describes the block that holds all of them as one
//! read-only mapping, although each page of code in it is readable and executable.

use std::ffi::{CStr, c_char};
use std::sync::atomic::AtomicU8;

use super::fixtures;
use crate::engine::write_code;
use crate::sys::{Native, Prot, System};

const CODE: Prot = Prot(Prot::READ | Prot::EXECUTE);

fn protection(address: u64) -> Option<Prot> {
    Native
        .protection(address)
        .expect("the protection is readable")
}

#[test]
fn protection_is_that_of_the_page_and_not_of_its_block() {
    let _code = fixtures::lock();
    // Writable, because macOS puts constants into the executable segment.
    static DATA: AtomicU8 = AtomicU8::new(0);
    for name in [c"getpid", c"memcpy", c"dlopen"] {
        // SAFETY: dlsym only reads the loaded images' symbol tables.
        let function = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
        assert_eq!(protection(function.addr() as u64), Some(CODE), "{name:?}");
    }
    let own = super::request(fixtures::all::lhf_plain()).target;
    assert_eq!(protection(own), Some(CODE), "a function of this program");
    let data = protection((&raw const DATA).addr() as u64).expect("a static is mapped");
    assert_eq!(data.0 & Prot::EXECUTE, 0, "a static is not code");
    assert_eq!(protection(0x1000), None, "nothing is mapped at the bottom");
}

/// Changes `zlibVersion` in this process's private copy of its page. libz is loaded for this test
/// alone, and none of the code the engine runs lies on that page.
#[test]
fn changed_page_of_a_system_library_keeps_its_exact_protection_and_runs() {
    let _code = fixtures::lock();
    // SAFETY: libz is a system library whose initializers have no effect on this process.
    let libz = unsafe { libc::dlopen(c"/usr/lib/libz.1.dylib".as_ptr(), libc::RTLD_NOW) };
    assert!(!libz.is_null(), "libz is part of macOS");
    // SAFETY: the handle is open and the names are NUL-terminated.
    let (version, neighbour) = unsafe {
        (
            libc::dlsym(libz, c"zlibVersion".as_ptr()),
            libc::dlsym(libz, c"zlibCompileFlags".as_ptr()),
        )
    };
    assert!(!version.is_null() && !neighbour.is_null(), "both exist");
    let at = version.addr() as u64;
    assert_eq!(at >> 14, neighbour.addr() as u64 >> 14, "on one page");
    // SAFETY: both have these signatures in zlib.h.
    let (call, call_neighbour) = unsafe {
        (
            std::mem::transmute::<*mut libc::c_void, extern "C" fn() -> *const c_char>(version),
            std::mem::transmute::<*mut libc::c_void, extern "C" fn() -> u64>(neighbour),
        )
    };
    let flags = call_neighbour();
    let before = protection(at);
    assert_eq!(before, Some(CODE));
    // mov x0, #0; ret
    let null: Vec<u8> = [0xd280_0000_u32, 0xd65f_03c0]
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .collect();
    let original = fixtures::code(version.addr(), null.len());
    // SAFETY: only this test uses libz, and the page holds none of the code that patches it.
    unsafe { write_code(&mut Native, at, &null, &original) }.expect("macOS allows a private copy");
    // Checked before the first call: a page that lost its execute right would end this process.
    assert_eq!(protection(at), before, "exactly the protection from before");
    assert!(call().is_null(), "the changed code runs");
    assert_eq!(call_neighbour(), flags, "the rest of the page still runs");
    // SAFETY: as above.
    unsafe { write_code(&mut Native, at, &original, &null) }.expect("the bytes go back");
    assert_eq!(protection(at), before, "exactly the protection from before");
    // SAFETY: zlibVersion returns a static NUL-terminated string.
    let version = unsafe { CStr::from_ptr(call()) };
    assert!(version.to_bytes().starts_with(b"1."), "{version:?}");
}
