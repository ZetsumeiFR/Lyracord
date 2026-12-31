//! Each refusal names its reason and leaves every byte of the function as it was.

use lyracord_hook::{Function, Hook, HookError};

use crate::fixtures::{self, Fixture, Unary, all};
use crate::target;

/// Installs on `fixture` presented as `len` bytes long and returns the refusal. Some refused
/// fixtures are not valid to run (they fault by design), so only the bytes are compared here.
fn refusal(fixture: Fixture, len: usize) -> HookError {
    let _code = fixtures::lock();
    let before = fixture.code();
    let detour: Unary = fixtures::plus_thousand;
    // SAFETY: the fixture is one whole function (or a prefix of one) kept off other test threads.
    let result = unsafe { Hook::install(target(fixture.function, len), detour) };
    assert_eq!(fixture.code(), before, "no byte changed");
    result.expect_err("the hook is refused")
}

#[cfg(target_arch = "x86_64")]
mod x86_64 {
    use super::{HookError, all, fixtures, refusal};

    #[test]
    fn two_byte_function_is_too_short() {
        let fixture = all::lhf_two_byte();
        assert_eq!(
            refusal(fixture, fixture.len),
            HookError::TooShort {
                needed: 5,
                available: 2
            }
        );
        let _code = fixtures::lock();
        assert_eq!((fixture.function)(0x1_0000_0003), 3, "it still runs");
    }

    #[test]
    fn loop_back_to_the_entry_is_a_branch_into_the_patch() {
        let fixture = all::lhf_loop_entry();
        assert_eq!(
            refusal(fixture, fixture.len),
            HookError::BranchIntoPatch { from: 4, to: 0 }
        );
        let _code = fixtures::lock();
        assert_eq!((fixture.function)(3), 5, "it still runs");
    }

    #[test]
    fn later_branch_into_the_middle_of_the_patch() {
        let fixture = all::lhf_mid_branch();
        assert_eq!(
            refusal(fixture, fixture.len),
            HookError::BranchIntoPatch { from: 9, to: 2 }
        );
    }

    #[test]
    fn jrcxz_cannot_be_moved() {
        let fixture = all::lhf_jrcxz();
        assert!(matches!(
            refusal(fixture, fixture.len),
            HookError::Unmovable { offset: 0, .. }
        ));
    }

    #[test]
    fn call_before_the_end_of_the_moved_bytes_cannot_be_moved() {
        let fixture = all::lhf_call_early();
        assert!(matches!(
            refusal(fixture, fixture.len),
            HookError::Unmovable { offset: 0, .. }
        ));
    }

    #[test]
    fn undecodable_bytes() {
        let fixture = all::lhf_bad();
        assert_eq!(
            refusal(fixture, fixture.len),
            HookError::Undecodable { offset: 0 }
        );
    }

    #[test]
    fn instruction_cut_by_the_end_of_the_function() {
        // push rbp; mov rbp, rsp; then the 4-byte lea is cut after 2 bytes.
        assert_eq!(
            refusal(all::lhf_plain(), 6),
            HookError::Undecodable { offset: 4 }
        );
    }
}

#[cfg(target_arch = "aarch64")]
mod aarch64 {
    use super::{HookError, all, fixtures, refusal};

    #[test]
    fn two_byte_function_is_too_short() {
        assert_eq!(
            refusal(all::lhf_short(), 2),
            HookError::TooShort {
                needed: 4,
                available: 2
            }
        );
    }

    #[test]
    fn loop_back_to_the_entry_is_a_branch_into_the_patch() {
        let fixture = all::lhf_loop_entry();
        assert_eq!(
            refusal(fixture, fixture.len),
            HookError::BranchIntoPatch { from: 4, to: 0 }
        );
        let _code = fixtures::lock();
        assert_eq!((fixture.function)(3), 5, "it still runs");
    }

    #[test]
    fn later_branch_onto_the_replaced_instruction() {
        let fixture = all::lhf_mid_branch();
        assert_eq!(
            refusal(fixture, fixture.len),
            HookError::BranchIntoPatch { from: 12, to: 4 }
        );
    }

    #[test]
    fn authenticated_call_cannot_be_moved() {
        let fixture = all::lhf_auth_call();
        assert!(matches!(
            refusal(fixture, fixture.len),
            HookError::Unmovable { offset: 0, .. }
        ));
    }

    #[test]
    fn unknown_branch_group_word() {
        let fixture = all::lhf_bad();
        assert_eq!(
            refusal(fixture, fixture.len),
            HookError::Undecodable { offset: 4 }
        );
    }

    #[test]
    fn length_that_cuts_an_instruction() {
        assert_eq!(
            refusal(all::lhf_plain(), 6),
            HookError::Undecodable { offset: 4 }
        );
    }
}

#[test]
fn second_hook_on_the_same_bytes_is_refused() {
    let fixture = all::lhf_plain();
    let _code = fixtures::lock();
    let detour: Unary = fixtures::plus_thousand;
    // SAFETY: one whole function, kept off other test threads by the code lock.
    let hook = unsafe { Hook::install(target(fixture.function, fixture.len), detour) }
        .expect("the first hook installs");
    fixtures::set_original(hook.original() as usize);
    let patched = fixture.code();
    // SAFETY: as above.
    let second = unsafe { Hook::install(target(fixture.function, fixture.len), detour) };
    assert_eq!(second.err(), Some(HookError::AlreadyHooked));
    assert_eq!(
        fixture.code(),
        patched,
        "the first hook's bytes are untouched"
    );
    assert_eq!((fixture.function)(1), 1008, "the first hook still runs");
    // SAFETY: no thread is inside the trampoline or will call it again.
    unsafe { hook.remove() }.expect("the first hook is removed");
}

/// Tries to hook `len` bytes at `address`, which overlap a hook on `hooked`.
fn assert_overlap_is_refused(hooked: Fixture, address: usize, len: usize) {
    let detour: Unary = fixtures::plus_thousand;
    // SAFETY: one whole function; the caller holds the code lock.
    let hook = unsafe { Hook::install(target(hooked.function, hooked.len), detour) }
        .expect("the first hook installs");
    let patched = fixtures::code(address, len);
    // SAFETY: never called; the range is code of our own fixtures.
    let overlapping = unsafe { Unary::from_address(address) };
    // SAFETY: as above.
    let second = unsafe { Hook::install(target(overlapping, len), detour) };
    assert_eq!(second.err(), Some(HookError::AlreadyHooked));
    assert_eq!(fixtures::code(address, len), patched, "no byte changed");
    // SAFETY: nothing ran the trampoline.
    unsafe { hook.remove() }.expect("the first hook is removed");
}

#[test]
fn hook_that_overlaps_an_installed_one_is_refused() {
    let _code = fixtures::lock();
    // Starts at the patch of a hook, which lies behind a landing pad.
    #[cfg(target_arch = "x86_64")]
    let landing = all::lhf_endbr();
    #[cfg(target_arch = "aarch64")]
    let landing = all::lhf_bti();
    assert_overlap_is_refused(landing, landing.address() + 4, landing.len - 4);
    // Starts before a hooked function and runs into it.
    let (a, b) = (all::lhf_neighbor_a(), all::lhf_neighbor_b());
    assert_overlap_is_refused(b, a.address(), a.len + b.len);
}
