//! A small program with anchors and functions the tests know. It is compiled and linked by the
//! tests, and never started.

#![no_std]
#![no_main]

mod code;
mod shared;

use core::hint::black_box;
use core::panic::PanicInfo;

/// The same text in two places.
#[used]
static TWICE: [[u8; 24]; 2] = [*b"lyracord fixture: twice."; 2];

#[used]
static KEPT: [unsafe extern "C" fn(); code::ALL.len()] = code::ALL;
#[used]
static KEPT_SHARED: [unsafe extern "C" fn(); shared::ALL.len()] = shared::ALL;

/// Starts as zero, so the file has no bytes for it.
#[unsafe(no_mangle)]
static mut ZEROED: u64 = 0;

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    // SAFETY: never run.
    unsafe { black_box(&raw mut ZEROED).write_volatile(1) };
    0
}

#[panic_handler]
fn panic(_: &PanicInfo<'_>) -> ! {
    loop {}
}
