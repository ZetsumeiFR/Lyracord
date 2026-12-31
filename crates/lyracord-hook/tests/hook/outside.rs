//! Code outside the function that jumps into it: the engine cannot see such a jump, so the caller
//! names it. One into the replaced bytes is refused, one right behind them keeps working.

use std::sync::atomic::AtomicU8;

use lyracord_hook::{Hook, HookError, OutsideJumps, Target};

use crate::fixtures::{self, Fixture, Unary, all};

/// Where the outside part of `lhf_split_into` jumps back to, inside the replaced bytes, which start
/// behind its landing pad.
const INTO: usize = if cfg!(target_arch = "x86_64") { 7 } else { 4 };
/// The first byte behind the replaced ones, where the outside part of `lhf_split_after` returns.
const AFTER: usize = if cfg!(target_arch = "x86_64") { 5 } else { 4 };

fn install(fixture: Fixture, jumps: &[usize]) -> Result<Hook<Unary>, HookError> {
    let detour: Unary = fixtures::plus_thousand;
    // SAFETY: `jumps` lists every jump into the fixture from its outside part.
    let outside = unsafe { OutsideJumps::searched(jumps) };
    // SAFETY: one whole function; callers hold the code lock.
    unsafe { Hook::install(Target::new(fixture.function, fixture.len, outside), detour) }
}

#[test]
fn split_function_whose_other_part_jumps_into_the_patch_is_refused_and_still_runs() {
    let fixture = all::lhf_split_into();
    let _code = fixtures::lock();
    let before = fixture.code();
    let result = install(fixture, &[fixture.address() + INTO]).map(|hook| {
        // SAFETY: nothing ran the trampoline.
        unsafe { hook.remove() }.expect("an unexpected hook is removed");
    });
    assert_eq!(result, Err(HookError::OutsideJump { to: INTO }));
    assert_eq!(fixture.code(), before, "no byte changed");
    for x in [0, 1] {
        assert_eq!((fixture.function)(x), (fixture.expected)(x));
    }
}

#[test]
fn split_function_whose_other_part_jumps_behind_the_patch_runs_hooked() {
    let fixture = all::lhf_split_after();
    let _code = fixtures::lock();
    let hook = install(fixture, &[fixture.address() + AFTER]).expect("the hook installs");
    fixtures::set_original(hook.original() as usize);
    for x in [0, 1, 7] {
        assert_eq!((fixture.function)(x), (fixture.expected)(x) + 1000);
    }
    // SAFETY: no thread is inside the trampoline or will call it again.
    unsafe { hook.remove() }.expect("the hook is removed");
}

#[test]
fn addresses_relative_to_the_image_are_refused_instead_of_matching_nothing() {
    let fixture = all::lhf_split_after();
    let _code = fixtures::lock();
    let before = fixture.code();
    // A real jump behind the patch, then one given as an offset in the image.
    let jumps = [fixture.address() + AFTER, 0x1234];
    let result = install(fixture, &jumps).map(|hook| {
        // SAFETY: nothing ran the trampoline.
        unsafe { hook.remove() }.expect("an unexpected hook is removed");
    });
    assert_eq!(result, Err(HookError::OutsideAddress { address: 0x1234 }));
    assert_eq!(fixture.code(), before, "no byte changed");
}

#[test]
fn data_is_refused_and_code_of_a_system_library_is_accepted() {
    // Writable, because macOS puts constants into the executable segment.
    static DATA: AtomicU8 = AtomicU8::new(0);
    let fixture = all::lhf_split_after();
    let _code = fixtures::lock();
    let install_and_remove = |address: usize| {
        install(fixture, &[address]).map(|hook| {
            // SAFETY: nothing ran the trampoline.
            unsafe { hook.remove() }.expect("the hook is removed");
        })
    };
    let data = (&raw const DATA).addr();
    assert_eq!(
        install_and_remove(data),
        Err(HookError::OutsideAddress { address: data })
    );
    // SAFETY: dlsym only reads the loaded images' symbol tables.
    let getpid = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"getpid".as_ptr()) };
    assert_eq!(install_and_remove(getpid.addr()), Ok(()));
}

#[test]
fn only_addresses_in_the_replaced_bytes_are_refused() {
    let fixture = all::lhf_split_after();
    let _code = fixtures::lock();
    let entry = fixture.address();
    for to in 0..AFTER {
        // The listed address is one of several, and not the first.
        let result = install(fixture, &[entry + AFTER, entry + to]).map(|_| ());
        assert_eq!(result, Err(HookError::OutsideJump { to }), "offset {to}");
    }
    for address in [entry - 1, entry + AFTER, entry + fixture.len] {
        let hook = install(fixture, &[address]).expect("the hook installs");
        // SAFETY: nothing ran the trampoline.
        unsafe { hook.remove() }.expect("the hook is removed");
    }
}
