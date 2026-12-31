//! A small program whose strings, calls, tables and panics the tests know. It is compiled and
//! linked by the tests, and never started.

#![no_std]
#![no_main]

use core::arch::{asm, global_asm};
use core::hint::black_box;
use core::panic::PanicInfo;
use core::sync::atomic::{AtomicU64, Ordering};

unsafe extern "C" {
    /// Stands for any function of another library.
    safe fn getpid() -> i32;
}

#[unsafe(no_mangle)]
pub static KNOWN_TEXT: [u8; 28] = *b"lyracord fixture text \xc3\xa9 end";

#[unsafe(no_mangle)]
pub static TEXT_POINTER: &[u8; 28] = &KNOWN_TEXT;

#[unsafe(no_mangle)]
pub static FUNCTION_TABLE: [extern "C" fn(u64) -> u64; 3] = [callee_one, callee_two, callee_one];

#[unsafe(no_mangle)]
pub static COUNTER: AtomicU64 = AtomicU64::new(0x1122_3344_5566_7788);

/// Holds the same text twice, one overlapping the other, and once more.
#[unsafe(no_mangle)]
pub static REPEATED: [u8; 11] = *b"xyxyxy-xyxy";

/// Has no bytes in the file.
#[unsafe(no_mangle)]
pub static ZEROED: AtomicU64 = AtomicU64::new(0);

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn callee_one(value: u64) -> u64 {
    black_box(value).wrapping_mul(3)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn callee_two(value: u64) -> u64 {
    black_box(value).rotate_left(5)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn calls_both(value: u64) -> u64 {
    callee_one(value) ^ callee_two(value.wrapping_add(1))
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn tail_calls_two(value: u64) -> u64 {
    callee_two(value ^ 9)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn calls_external() -> i32 {
    getpid().wrapping_add(1)
}

/// Calls `callee_two` through its slot in the global offset table.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn calls_through_slot() {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: the callee follows the C convention and the stack is aligned by the compiler.
    unsafe {
        asm!("call qword ptr [rip + callee_two@GOTPCREL]", clobber_abi("C"));
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: as above.
    unsafe {
        asm!(
            "adrp x8, _callee_two@GOTPAGE",
            "ldr x8, [x8, _callee_two@GOTPAGEOFF]",
            "mov x9, x8",
            "blr x9",
            clobber_abi("C")
        );
    }
}

// What a linker writes for a function it only reaches through a slot.
#[cfg(target_arch = "x86_64")]
global_asm!(
    ".globl stub_of_one",
    "stub_of_one:",
    "endbr64",
    "jmp qword ptr [rip + callee_one@GOTPCREL]"
);
#[cfg(target_arch = "aarch64")]
global_asm!(
    ".globl _stub_of_one",
    ".p2align 2",
    "_stub_of_one:",
    "adrp x16, _callee_one@GOTPAGE",
    "ldr x16, [x16, _callee_one@GOTPAGEOFF]",
    "br x16"
);

// Every way to call a function: named, through a slot, and through a stub. In between are forms
// that look alike and read something else than a slot of this image.
#[cfg(target_arch = "x86_64")]
global_asm!(
    ".globl calls_every_way",
    "calls_every_way:",
    ".cfi_startproc",
    "call callee_one",
    "call qword ptr [rip + FUNCTION_TABLE]",
    "call qword ptr cs:[rip + FUNCTION_TABLE]",
    "call qword ptr fs:[rip + FUNCTION_TABLE]",
    "call qword ptr gs:[rip + FUNCTION_TABLE]",
    "call qword ptr [eip + FUNCTION_TABLE]",
    "call stub_plain",
    "call stub_marked",
    "call stub_fs",
    "call stub_marked_gs",
    "call stub_eip",
    "call stub_far",
    "ret",
    ".cfi_endproc",
    // Belongs to no function.
    ".globl after_calls_every_way",
    "after_calls_every_way:",
    ".quad 0",
    ".globl stub_plain, stub_marked, stub_fs, stub_marked_gs, stub_eip, stub_far",
    "stub_plain: jmp qword ptr [rip + FUNCTION_TABLE]",
    "stub_marked: endbr64",
    "jmp qword ptr [rip + FUNCTION_TABLE]",
    "stub_fs: jmp qword ptr fs:[rip + FUNCTION_TABLE]",
    "stub_marked_gs: endbr64",
    "jmp qword ptr gs:[rip + FUNCTION_TABLE]",
    "stub_eip: jmp qword ptr [eip + FUNCTION_TABLE]",
    "stub_far: jmp fword ptr [rip + FUNCTION_TABLE]",
);
#[cfg(target_arch = "aarch64")]
global_asm!(
    ".p2align 3",
    ".globl _calls_every_way",
    "_calls_every_way:",
    "bl _callee_one",
    "adrp x8, _FUNCTION_TABLE@PAGE",
    "ldr x8, [x8, _FUNCTION_TABLE@PAGEOFF]",
    "blr x8",
    "adrp x8, _callee_one@PAGE",
    "add x8, x8, _callee_one@PAGEOFF",
    "blr x8",
    // What is stored inside the code is never a pointer that the loader has set.
    "ldr x8, 1f",
    "blr x8",
    "adrp x8, _KNOWN_TEXT@PAGE",
    "add x8, x8, _KNOWN_TEXT@PAGEOFF",
    "blr x8",
    "bl _stub_plain",
    "bl _stub_far",
    "bl _stub_half",
    "bl _stub_data",
    "bl _stub_literal",
    "ret",
    ".p2align 3",
    "1: .quad 0",
    ".globl _stub_plain, _stub_far, _stub_half, _stub_data, _stub_literal",
    "_stub_plain: adrp x16, _FUNCTION_TABLE@PAGE",
    "ldr x16, [x16, _FUNCTION_TABLE@PAGEOFF]",
    "br x16",
    "_stub_far: adrp x16, _callee_one@PAGE",
    "add x16, x16, _callee_one@PAGEOFF",
    "br x16",
    "_stub_half: adrp x16, _FUNCTION_TABLE@PAGE",
    "ldr w16, [x16, _FUNCTION_TABLE@PAGEOFF]",
    "br x16",
    "_stub_data: adrp x16, _KNOWN_TEXT@PAGE",
    "add x16, x16, _KNOWN_TEXT@PAGEOFF",
    "br x16",
    "_stub_literal: adrp x16, 2f@PAGE",
    "ldr x16, [x16, 2f@PAGEOFF]",
    "br x16",
    ".p2align 3",
    "2: .quad 0",
);

unsafe extern "C" {
    fn stub_of_one(value: u64) -> u64;
    fn calls_every_way();
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn calls_stub() {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: the stub leads to a function that follows the C convention.
    unsafe {
        asm!("call {}", sym stub_of_one, clobber_abi("C"));
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: as above.
    unsafe {
        asm!("bl {}", sym stub_of_one, clobber_abi("C"));
    }
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn reads_text() -> *const u8 {
    black_box(KNOWN_TEXT.as_ptr())
}

/// Loads the pointer from its slot, in the shortest way.
#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn reads_text_pointer() -> *const u8 {
    let text: *const u8;
    #[cfg(target_arch = "x86_64")]
    // SAFETY: reads a valid static.
    unsafe {
        asm!("mov {}, qword ptr [rip + {}]", out(reg) text, sym TEXT_POINTER);
    }
    #[cfg(target_arch = "aarch64")]
    // SAFETY: as above.
    unsafe {
        asm!(
            "adrp {text}, {slot}@PAGE",
            "ldr {text}, [{text}, {slot}@PAGEOFF]",
            text = out(reg) text,
            slot = sym TEXT_POINTER,
        );
    }
    text
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn reads_counter() -> u64 {
    COUNTER.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn writes_counter(value: u64) {
    COUNTER.store(value, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn calls_table(index: usize) -> u64 {
    black_box(&FUNCTION_TABLE)[index % 3](1)
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn panics_first(value: u64) {
    if value == 7 {
        panic!("planned one");
    }
}

#[unsafe(no_mangle)]
#[inline(never)]
pub extern "C" fn panics_second(value: u64) {
    match value {
        8 => panic!("planned two"),
        _ => {}
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn main() -> i32 {
    calls_through_slot();
    calls_stub();
    // SAFETY: this program is never started.
    unsafe { calls_every_way() };
    ZEROED.store(1, Ordering::Relaxed);
    panics_first(calls_both(1));
    panics_second(tail_calls_two(2));
    writes_counter(reads_counter() + calls_table(1));
    black_box((reads_text(), reads_text_pointer(), &REPEATED));
    calls_external()
}

/// Named by the compiled `core` library, never called.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub extern "C" fn rust_eh_personality() {}

#[panic_handler]
fn panic(info: &PanicInfo<'_>) -> ! {
    black_box(info.location());
    loop {}
}
