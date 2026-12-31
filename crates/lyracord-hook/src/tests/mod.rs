//! Engine tests that need its internals: injected system-call failures, forced trampoline
//! placement, and the decoders compared with an independent disassembler.

#[path = "../../tests/fixtures/mod.rs"]
mod fixtures;

mod disasm;
mod faults;
mod placement;
#[cfg(target_os = "macos")]
mod system_code;

use crate::abort_on_unwind;
use crate::engine::{self, Installed, Request};
use crate::sys::{Native, System};
use fixtures::{Fixture, Unary};

fn request(fixture: Fixture) -> Request<'static> {
    let detour: Unary = fixtures::plus_thousand;
    Request {
        target: fixture.address() as u64,
        len: fixture.len,
        detour: detour as usize as u64,
        outside: &[],
    }
}

/// Points [`fixtures::plus_thousand`] at the hook's trampoline.
fn use_trampoline(hook: &Installed) {
    fixtures::set_original(hook.trampoline() as usize);
}

/// Installs through `system`, the caller holding the code lock.
fn install(system: &mut impl System, fixture: Fixture) -> Result<Installed, crate::HookError> {
    // SAFETY: fixtures are whole functions and the code lock keeps other test threads off them.
    unsafe { engine::install(system, request(fixture)) }
}

/// Removes through `system`, the caller holding the code lock.
fn remove(system: &mut impl System, hook: &Installed) -> Result<(), crate::HookError> {
    // SAFETY: no thread is inside the trampoline or will call it again.
    unsafe { engine::remove(system, hook) }
}

/// Installs and removes with the real system calls, checking the hook on the way.
fn round_trip(fixture: Fixture) {
    let before = fixture.code();
    let hook = install(&mut Native, fixture).expect("the hook installs");
    use_trampoline(&hook);
    assert_eq!(
        (fixture.function)(9),
        (fixture.expected)(9).wrapping_add(1000)
    );
    remove(&mut Native, &hook).expect("the hook is removed");
    assert_eq!(fixture.code(), before);
}
