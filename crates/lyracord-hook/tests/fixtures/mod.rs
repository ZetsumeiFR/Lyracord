//! The assembly functions the hook tests patch, what each computes, and a detour for them.
//!
//! Shared by the unit tests in `src/` and the integration tests in `tests/hook/`.
#![allow(dead_code, unsafe_code)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::abort_on_unwind;

#[cfg(target_arch = "x86_64")]
core::arch::global_asm!(include_str!("x86_64.s"));
#[cfg(target_arch = "aarch64")]
core::arch::global_asm!(include_str!("aarch64.s"));

/// The signature of every fixture.
pub type Unary = extern "C" fn(u64) -> u64;

/// The type through which a detour calls the original of a fixture.
pub type UnaryOriginal = extern "C-unwind" fn(u64) -> u64;

/// One fixture: its code and what it returns when nothing is hooked.
#[derive(Clone, Copy)]
pub struct Fixture {
    pub function: Unary,
    pub len: usize,
    pub expected: fn(u64) -> u64,
}

impl Fixture {
    pub fn address(self) -> usize {
        self.function as usize
    }

    /// The current bytes of the function.
    pub fn code(self) -> Vec<u8> {
        code(self.address(), self.len)
    }
}

/// Reads `len` bytes of code.
pub fn code(address: usize, len: usize) -> Vec<u8> {
    // SAFETY: callers pass the address and length of a fixture or of a hook's patch, which are
    // mapped readable code for the whole test run.
    unsafe { std::slice::from_raw_parts(address as *const u8, len) }.to_vec()
}

macro_rules! fixtures {
    ($($name:ident, $end:ident => $expected:expr;)*) => {
        mod raw {
            unsafe extern "C" {
                $(pub safe fn $name(x: u64) -> u64; pub safe static $end: u8;)*
            }
        }
        $(
            pub fn $name() -> Fixture {
                let function: Unary = raw::$name;
                Fixture {
                    function,
                    len: (&raw const raw::$end).addr() - function as usize,
                    expected: $expected,
                }
            }
        )*
    };
}

#[cfg(target_arch = "x86_64")]
pub mod all {
    use super::{Fixture, Unary};

    fixtures! {
        lhf_plain, lhf_plain_end => |x| x + 7;
        lhf_rip_lea, lhf_rip_lea_end => |x| x + 100;
        lhf_rip_load, lhf_rip_load_end => |x| x + 100;
        lhf_rip_imm, lhf_rip_imm_end => |x| x + 1;
        lhf_jcc_short, lhf_jcc_short_end => |x| if x == 0 { 55 } else { x + 2 };
        lhf_jcc_near, lhf_jcc_near_end => |x| if x == 0 { 55 } else { x + 2 };
        lhf_jmp_short, lhf_jmp_short_end => |x| x + 3;
        lhf_jmp_near, lhf_jmp_near_end => |x| x + 4;
        lhf_call_rel, lhf_call_rel_end => |x| x + 40;
        lhf_call_rip, lhf_call_rip_end => |x| x + 40;
        lhf_endbr, lhf_endbr_end => |x| x + 9;
        lhf_neighbor_a, lhf_neighbor_a_end => |x| x + 11;
        lhf_neighbor_b, lhf_neighbor_b_end => |x| x + 12;
        lhf_page_edge, lhf_page_edge_end => |x| x + 13;
        lhf_split_into, lhf_split_into_end => |x| if x == 0 { 15 } else { x + 14 };
        lhf_split_after, lhf_split_after_end => |x| if x == 0 { 15 } else { x + 14 };
        lhf_calls_argument, lhf_calls_argument_end => |x| x;
        lhf_two_byte, lhf_two_byte_end => |x| x & 0xffff_ffff;
        lhf_loop_entry, lhf_loop_entry_end => |_| 5;
        lhf_mid_branch, lhf_mid_branch_end => |x| x.max(1);
        lhf_jrcxz, lhf_jrcxz_end => |x| x + 1;
        lhf_call_early, lhf_call_early_end => |x| x + 1;
        lhf_bad, lhf_bad_end => |x| x;
    }
}

#[cfg(target_arch = "aarch64")]
pub mod all {
    use super::{Fixture, Unary};

    fixtures! {
        lhf_plain, lhf_plain_end => |x| x + 7;
        lhf_adr, lhf_adr_end => |x| x + 100;
        lhf_adrp, lhf_adrp_end => |x| x + 100;
        lhf_ldr_x, lhf_ldr_x_end => |x| x + 100;
        lhf_ldr_w, lhf_ldr_w_end => |x| x + 0xffff_fffb;
        lhf_ldrsw, lhf_ldrsw_end => |x| x.wrapping_sub(5);
        lhf_ldr_s, lhf_ldr_s_end => |x| x + 0x4120_0000;
        lhf_ldr_d, lhf_ldr_d_end => |x| x + 0x1_2345_6789;
        lhf_ldr_q, lhf_ldr_q_end => |x| x + 0x2222;
        lhf_prfm, lhf_prfm_end => |x| x + 4;
        lhf_b, lhf_b_end => |x| x + 3;
        lhf_cbz, lhf_cbz_end => |x| if x == 0 { 55 } else { x + 2 };
        lhf_cbnz, lhf_cbnz_end => |x| if x == 0 { 55 } else { x + 2 };
        lhf_tbz, lhf_tbz_end => |x| if x & 8 == 0 { x + 1 } else { x + 2 };
        lhf_tbnz, lhf_tbnz_end => |x| if x & 8 != 0 { x + 1 } else { x + 2 };
        lhf_bti, lhf_bti_end => |x| x + 9;
        lhf_pac, lhf_pac_end => |x| x + 9;
        lhf_neighbor_a, lhf_neighbor_a_end => |x| x + 11;
        lhf_neighbor_b, lhf_neighbor_b_end => |x| x + 12;
        lhf_page_edge, lhf_page_edge_end => |x| x + 13;
        lhf_bcond, lhf_bcond_end => |x| x + 2;
        lhf_bl, lhf_bl_end => |x| x + 41;
        lhf_blr, lhf_blr_end => |x| x + 41;
        lhf_split_into, lhf_split_into_end => |x| if x == 0 { 15 } else { x + 14 };
        lhf_split_after, lhf_split_after_end => |x| if x == 0 { 15 } else { x + 14 };
        lhf_calls_argument, lhf_calls_argument_end => |x| x;
        lhf_short, lhf_short_end => |x| x;
        lhf_loop_entry, lhf_loop_entry_end => |_| 5;
        lhf_mid_branch, lhf_mid_branch_end => |x| if x < 9 { 10 } else { x + 1 };
        lhf_auth_call, lhf_auth_call_end => |x| x;
        lhf_bad, lhf_bad_end => |x| x;
    }
}

/// The fixtures with a relocated form that Rust can call directly.
pub fn forms() -> Vec<Fixture> {
    #[cfg(target_arch = "x86_64")]
    let forms = vec![
        all::lhf_plain(),
        all::lhf_rip_lea(),
        all::lhf_rip_load(),
        all::lhf_rip_imm(),
        all::lhf_jcc_short(),
        all::lhf_jcc_near(),
        all::lhf_jmp_short(),
        all::lhf_jmp_near(),
        all::lhf_call_rel(),
        all::lhf_call_rip(),
        all::lhf_endbr(),
        all::lhf_page_edge(),
    ];
    #[cfg(target_arch = "aarch64")]
    let forms = vec![
        all::lhf_plain(),
        all::lhf_adr(),
        all::lhf_adrp(),
        all::lhf_ldr_x(),
        all::lhf_ldr_w(),
        all::lhf_ldrsw(),
        all::lhf_ldr_s(),
        all::lhf_ldr_d(),
        all::lhf_ldr_q(),
        all::lhf_prfm(),
        all::lhf_b(),
        all::lhf_cbz(),
        all::lhf_cbnz(),
        all::lhf_tbz(),
        all::lhf_tbnz(),
        all::lhf_bti(),
        all::lhf_pac(),
        all::lhf_page_edge(),
    ];
    forms
}

#[cfg(target_arch = "aarch64")]
pub mod harness {
    //! Calls for fixtures that need a special entry state, and the assembly detours for them.
    unsafe extern "C" {
        /// Runs `f(x)` with the condition flags set to `nzcv`.
        pub safe fn lhf_enter_flags(f: usize, x: u64, nzcv: u64) -> u64;
        /// Runs `f(x)` with `x1 = helper` and its continuation in `x10`.
        pub safe fn lhf_enter_x10(f: usize, x: u64, helper: usize) -> u64;
        pub safe fn lhf_flags_detour(x: u64) -> u64;
        pub safe fn lhf_x10_detour(x: u64) -> u64;
        pub safe fn lhf_helper(x: u64) -> u64;
        pub safe static mut lhf_asm_original: usize;
    }

    /// The Z flag in NZCV.
    pub const ZERO: u64 = 1 << 30;

    /// Sets the function the assembly detours call.
    pub fn set_original(address: usize) {
        // SAFETY: the code lock serializes every test that reads or writes this word.
        unsafe { (&raw mut lhf_asm_original).write_volatile(address) }
    }
}

unsafe extern "C" {
    safe static lhf_ret_seen: u64;
}

/// The return address the assembly helper saw last.
pub fn return_seen() -> usize {
    // SAFETY: the helper writes the word only while the code lock is held by the reading test.
    let seen = unsafe { (&raw const lhf_ret_seen).read_volatile() };
    usize::try_from(seen).expect("64-bit addresses")
}

static CODE: Mutex<()> = Mutex::new(());

/// Serializes tests that patch or run fixtures: on macOS a page being patched is not executable.
pub fn lock() -> MutexGuard<'static, ()> {
    CODE.lock().unwrap_or_else(PoisonError::into_inner)
}

static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

/// Sets the address of the function [`plus_thousand`] calls.
pub fn set_original(address: usize) {
    ORIGINAL.store(address, Ordering::SeqCst);
}

/// A detour: the original result plus 1000.
pub extern "C" fn plus_thousand(x: u64) -> u64 {
    let address = ORIGINAL.load(Ordering::SeqCst);
    // SAFETY: tests store the trampoline of the installed hook before calling the target.
    let original = unsafe { std::mem::transmute::<usize, UnaryOriginal>(address) };
    abort_on_unwind(|| original(x)).wrapping_add(1000)
}
