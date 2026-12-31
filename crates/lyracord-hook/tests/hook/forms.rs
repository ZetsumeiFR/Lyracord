//! Every relocated instruction form: the detour runs, the original still computes its result, and
//! removal puts back the exact bytes.

use lyracord_hook::Hook;

use crate::fixtures::{self, Fixture, Unary, all};
use crate::target;

const INPUTS: [u64; 6] = [0, 1, 8, 9, 15, 12345];

/// Hooks `fixture` with [`fixtures::plus_thousand`], runs `during` while it is hooked, removes it.
fn exercise(fixture: Fixture, during: impl Fn(Fixture)) {
    let _code = fixtures::lock();
    let before = fixture.code();
    let detour: Unary = fixtures::plus_thousand;
    // SAFETY: the fixture is one whole function and the code lock keeps other test threads off it.
    let hook = unsafe { Hook::install(target(fixture.function, fixture.len), detour) }
        .expect("the hook installs");
    fixtures::set_original(hook.original() as usize);
    assert_ne!(fixture.code(), before, "the entry was patched");
    for x in INPUTS {
        assert_eq!(
            (fixture.function)(x),
            (fixture.expected)(x).wrapping_add(1000),
            "detour for {x}"
        );
        assert_eq!(
            (hook.original())(x),
            (fixture.expected)(x),
            "original for {x}"
        );
    }
    during(fixture);
    // SAFETY: no thread is inside the trampoline or will call it again.
    unsafe { hook.remove() }.expect("the hook is removed");
    assert_eq!(fixture.code(), before, "the original bytes are back");
    for x in INPUTS {
        assert_eq!(
            (fixture.function)(x),
            (fixture.expected)(x),
            "unhooked result for {x}"
        );
    }
}

fn plain(fixture: Fixture) {
    exercise(fixture, |_| {});
}

#[test]
fn plain_entry() {
    plain(all::lhf_plain());
}

#[test]
fn function_crossing_a_page_boundary() {
    plain(all::lhf_page_edge());
}

#[cfg(target_arch = "x86_64")]
mod x86_64 {
    use super::{all, exercise, fixtures, plain};

    #[test]
    fn rip_relative_lea() {
        plain(all::lhf_rip_lea());
    }

    #[test]
    fn rip_relative_load() {
        plain(all::lhf_rip_load());
    }

    #[test]
    fn rip_relative_operand_followed_by_an_immediate() {
        plain(all::lhf_rip_imm());
    }

    #[test]
    fn short_conditional_branch() {
        plain(all::lhf_jcc_short());
    }

    #[test]
    fn near_conditional_branch() {
        plain(all::lhf_jcc_near());
    }

    #[test]
    fn short_jump() {
        plain(all::lhf_jmp_short());
    }

    #[test]
    fn near_jump() {
        plain(all::lhf_jmp_near());
    }

    #[test]
    fn relative_call_returns_to_the_original_address() {
        exercise(all::lhf_call_rel(), |fixture| {
            (fixture.function)(1);
            assert_eq!(fixtures::return_seen(), fixture.address() + 5);
        });
    }

    #[test]
    fn rip_relative_indirect_call_returns_to_the_original_address() {
        exercise(all::lhf_call_rip(), |fixture| {
            (fixture.function)(1);
            assert_eq!(fixtures::return_seen(), fixture.address() + 6);
        });
    }

    #[test]
    fn endbr64_stays_at_the_entry() {
        exercise(all::lhf_endbr(), |fixture| {
            assert_eq!(fixture.code()[..4], [0xf3, 0x0f, 0x1e, 0xfa]);
        });
    }
}

#[cfg(target_arch = "aarch64")]
mod aarch64 {
    use lyracord_hook::Hook;

    use super::{all, exercise, plain};
    use crate::fixtures::{self, Fixture, Unary, harness};
    use crate::target;

    #[test]
    fn adr() {
        plain(all::lhf_adr());
    }

    #[test]
    fn adrp() {
        plain(all::lhf_adrp());
    }

    #[test]
    fn literal_loads() {
        for fixture in [
            all::lhf_ldr_x(),
            all::lhf_ldr_w(),
            all::lhf_ldrsw(),
            all::lhf_ldr_s(),
            all::lhf_ldr_d(),
            all::lhf_ldr_q(),
            all::lhf_prfm(),
        ] {
            plain(fixture);
        }
    }

    #[test]
    fn branch() {
        plain(all::lhf_b());
    }

    #[test]
    fn compare_and_branch() {
        plain(all::lhf_cbz());
        plain(all::lhf_cbnz());
    }

    #[test]
    fn test_and_branch() {
        plain(all::lhf_tbz());
        plain(all::lhf_tbnz());
    }

    #[test]
    fn bti_stays_at_the_entry() {
        exercise(all::lhf_bti(), |fixture| {
            assert_eq!(fixture.code()[..4], 0xd503_245f_u32.to_le_bytes());
        });
    }

    #[test]
    fn pointer_authentication_prologue_moves_with_its_frame() {
        plain(all::lhf_pac());
    }

    /// Hooks a fixture that needs a special entry state with an assembly detour.
    fn with_asm_detour(fixture: Fixture, detour: Unary, during: impl Fn(Fixture, usize)) {
        let _code = fixtures::lock();
        let before = fixture.code();
        // SAFETY: one whole function, kept off other test threads by the code lock.
        let hook = unsafe { Hook::install(target(fixture.function, fixture.len), detour) }
            .expect("the hook installs");
        harness::set_original(hook.original() as usize);
        during(fixture, hook.original() as usize);
        // SAFETY: no thread is inside the trampoline or will call it again.
        unsafe { hook.remove() }.expect("the hook is removed");
        assert_eq!(fixture.code(), before, "the original bytes are back");
    }

    #[test]
    fn conditional_branch() {
        let fixture = all::lhf_bcond();
        with_asm_detour(fixture, harness::lhf_flags_detour, |fixture, original| {
            let target = fixture.address();
            assert_eq!(harness::lhf_enter_flags(target, 7, harness::ZERO), 1055);
            assert_eq!(harness::lhf_enter_flags(target, 7, 0), 1009);
            assert_eq!(harness::lhf_enter_flags(original, 7, harness::ZERO), 55);
            assert_eq!(harness::lhf_enter_flags(original, 7, 0), 9);
        });
        let _code = fixtures::lock();
        assert_eq!(
            harness::lhf_enter_flags(fixture.address(), 7, harness::ZERO),
            55
        );
    }

    #[test]
    fn branch_with_link_returns_to_the_original_address() {
        let fixture = all::lhf_bl();
        with_asm_detour(fixture, harness::lhf_x10_detour, |fixture, original| {
            assert_eq!(harness::lhf_enter_x10(fixture.address(), 1, 0), 1042);
            assert_eq!(fixtures::return_seen(), fixture.address() + 4);
            assert_eq!(harness::lhf_enter_x10(original, 1, 0), 42);
        });
        let _code = fixtures::lock();
        assert_eq!(harness::lhf_enter_x10(fixture.address(), 1, 0), 42);
    }

    #[test]
    fn branch_with_link_to_register_returns_to_the_original_address() {
        let fixture = all::lhf_blr();
        let helper: Unary = harness::lhf_helper;
        let helper = helper as usize;
        with_asm_detour(fixture, harness::lhf_x10_detour, |fixture, original| {
            assert_eq!(harness::lhf_enter_x10(fixture.address(), 1, helper), 1042);
            assert_eq!(fixtures::return_seen(), fixture.address() + 4);
            assert_eq!(harness::lhf_enter_x10(original, 1, helper), 42);
        });
        let _code = fixtures::lock();
        assert_eq!(harness::lhf_enter_x10(fixture.address(), 1, helper), 42);
    }
}
