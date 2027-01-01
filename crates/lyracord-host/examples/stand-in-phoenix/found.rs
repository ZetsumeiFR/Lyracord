//! The functions that the library looks for.
//!
//! Four bytes anywhere near a function that could be the distance to its first instructions count as a jump
//! into it, and then it gets no hook. So these stand apart from all other code, out of reach of the small
//! numbers in it.

#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(
    ".macro stand_in_function name, factor, text:vararg",
    ".globl \\name",
    ".type \\name, @function",
    "\\name:",
    ".cfi_startproc",
    "lea rcx, [rip + \\name\\()_text]",
    "movzx ecx, byte ptr [rcx]",
    "imul rax, rdi, \\factor",
    "ret",
    ".cfi_endproc",
    ".size \\name, . - \\name",
    ".pushsection .rodata",
    "\\name\\()_text: .ascii \\text",
    ".popsection",
    ".balign 16, 0xcc",
    ".endm",
    ".skip 16384, 0xcc",
    ".balign 16, 0xcc",
    "stand_in_function stand_in_typing, 10, \"stand-in: the text of typing\"",
    "stand_in_function stand_in_ui, 100, \"stand-in: the text of the pages\"",
    "stand_in_function stand_in_palette, 1000, \"stand-in: the text of the colors\"",
    // The text behind a function tells the library which one it is; the rest is written in Rust.
    ".macro stand_in_entry name, text:vararg",
    ".globl \\name",
    ".type \\name, @function",
    "\\name:",
    ".cfi_startproc",
    "lea rcx, [rip + \\name\\()_text]",
    "movzx ecx, byte ptr [rcx]",
    "jmp \\name\\()_rest",
    ".cfi_endproc",
    ".size \\name, . - \\name",
    ".pushsection .rodata",
    "\\name\\()_text: .ascii \\text",
    ".popsection",
    ".balign 16, 0xcc",
    ".endm",
    "stand_in_entry stand_in_hand_over, \"stand-in: who gets the dispatcher\"",
    "stand_in_entry stand_in_change, \"stand-in: how a change is queued\"",
    // It jumps back to its own first instruction, so no hook can be put there.
    ".globl stand_in_telemetry",
    ".type stand_in_telemetry, @function",
    "stand_in_telemetry:",
    ".cfi_startproc",
    "2: sub rdi, 1",
    "jnz 2b",
    "lea rax, [rip + stand_in_telemetry_text]",
    "ret",
    ".cfi_endproc",
    ".size stand_in_telemetry, . - stand_in_telemetry",
    ".pushsection .rodata",
    "stand_in_telemetry_text: .ascii \"stand-in: the text of the reports\"",
    ".popsection",
    ".skip 16384, 0xcc",
);

#[cfg(target_arch = "x86_64")]
unsafe extern "C" {
    #[link_name = "stand_in_typing"]
    pub safe fn typing(number: u64) -> u64;
    #[link_name = "stand_in_ui"]
    pub safe fn ui(number: u64) -> u64;
    #[link_name = "stand_in_palette"]
    pub safe fn palette(number: u64) -> u64;
    /// `rounds` is more than 0.
    #[link_name = "stand_in_telemetry"]
    pub safe fn telemetry(rounds: u64) -> usize;
}

#[cfg(not(target_arch = "x86_64"))]
pub use portable::*;

#[cfg(not(target_arch = "x86_64"))]
mod portable {
    use std::hint::black_box;

    static TYPING: [u8; 32] = *b"stand-in: the text of typing....";
    static UI: [u8; 32] = *b"stand-in: the text of the pages.";
    static PALETTE: [u8; 32] = *b"stand-in: the text of the colors";

    #[inline(never)]
    pub extern "C" fn typing(number: u64) -> u64 {
        number * 10 + u64::from(black_box(&TYPING)[0] == b's') - 1
    }

    #[inline(never)]
    pub extern "C" fn ui(number: u64) -> u64 {
        number * 100 + u64::from(black_box(&UI)[0] == b's') - 1
    }

    #[inline(never)]
    pub extern "C" fn palette(number: u64) -> u64 {
        number * 1000 + u64::from(black_box(&PALETTE)[0] == b's') - 1
    }

    pub extern "C" fn telemetry(_: u64) -> usize {
        0
    }
}
