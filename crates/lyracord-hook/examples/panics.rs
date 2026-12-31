//! Test library for `tests/hook/unwind.rs`: a function that panics out of another copy of the
//! standard library than the one the test and its detour use, as the client's functions would.
#![allow(unsafe_code)]

#[unsafe(no_mangle)]
pub extern "C-unwind" fn lyracord_test_panics() -> u64 {
    println!("TARGET");
    panic!("the hooked function fails");
}
