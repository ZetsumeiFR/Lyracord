//! No panic crosses a detour, neither its own nor one of the function it hooks: the process aborts.

use std::os::unix::process::ExitStatusExt;
use std::process::Output;
use std::sync::OnceLock;

use lyracord_hook::Hook;

use crate::fixtures::{self, Unary, all};
use crate::native::{example, load};
use crate::{abort_on_unwind, child, target};

/// The detour ran, the panic did not reach the caller of the hooked function, the process aborted.
fn assert_aborted(output: &Output) {
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("DETOUR"), "the detour ran: {stdout}");
    assert!(
        !stdout.contains("UNWOUND"),
        "the panic did not unwind to the caller: {stdout}"
    );
    assert_eq!(
        output.status.signal(),
        Some(libc::SIGABRT),
        "{}",
        output.status
    );
}

extern "C" fn panicking_detour(_: u64) -> u64 {
    println!("DETOUR");
    panic!("the detour fails");
}

#[test]
fn panicking_detour_aborts_instead_of_unwinding() {
    assert_aborted(&child::run("unwind::panic_child"));
}

#[test]
#[ignore = "run in a child process by panicking_detour_aborts_instead_of_unwinding"]
fn panic_child() {
    if !child::is_child() {
        return;
    }
    let fixture = all::lhf_plain();
    let _code = fixtures::lock();
    let detour: Unary = panicking_detour;
    // SAFETY: one whole function; this child process runs only this test.
    let hook = unsafe { Hook::install(target(fixture.function, fixture.len), detour) }
        .expect("the hook installs");
    let caught = std::panic::catch_unwind(|| (fixture.function)(1));
    println!("UNWOUND {}", caught.is_err());
    drop(hook);
}

static HOOK: OnceLock<Hook<Unary>> = OnceLock::new();

/// Reports an unwind that passed the guard and is on its way to the end of the detour, where the
/// compiler of today aborts as well but the language promises nothing for a foreign panic.
struct PassedGuard;

impl Drop for PassedGuard {
    fn drop(&mut self) {
        println!("UNWOUND past the guard");
    }
}

extern "C" fn forwarding_detour(x: u64) -> u64 {
    println!("DETOUR");
    let hook = HOOK.get().expect("the hook is installed");
    let passed = PassedGuard;
    let result = abort_on_unwind(|| (hook.original())(x));
    std::mem::forget(passed);
    result + 1000
}

/// Reports a panic that got past the detour. The `catch_unwind` around it cannot: a panic of
/// another standard library aborts there too, but only after the frames below were unwound.
struct PassedDetour;

impl Drop for PassedDetour {
    fn drop(&mut self) {
        println!("UNWOUND past the detour");
    }
}

extern "C-unwind" fn returns() -> u64 {
    5
}

#[test]
fn panicking_target_aborts_at_the_guard_and_never_reaches_the_end_of_the_detour() {
    // The panic comes from another copy of the standard library, as one of the client would.
    let output = child::run("unwind::target_panic_child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("RETURNED 1005"), "a return works: {stdout}");
    assert!(stdout.contains("TARGET"), "the target ran: {stdout}");
    assert_aborted(&output);
}

#[test]
#[ignore = "run in a child process by panicking_target_aborts_at_the_guard_and_never_reaches_the_end_of_the_detour"]
fn target_panic_child() {
    if !child::is_child() {
        return;
    }
    let panics = load(&example("panics"), c"lyracord_test_panics");
    let fixture = all::lhf_calls_argument();
    let _code = fixtures::lock();
    let detour: Unary = forwarding_detour;
    // SAFETY: one whole function; this child process runs only this test.
    let hook = unsafe { Hook::install(target(fixture.function, fixture.len), detour) }
        .expect("the hook installs");
    assert!(HOOK.set(hook).is_ok(), "one hook");
    // SAFETY: only the ABI string differs; this is how a caller that lets panics pass sees it.
    let function =
        unsafe { std::mem::transmute::<Unary, extern "C-unwind" fn(u64) -> u64>(fixture.function) };
    println!("RETURNED {}", function(returns as *const () as u64));
    let caught = std::panic::catch_unwind(|| {
        let _reached = PassedDetour;
        function(panics as u64)
    });
    println!("UNWOUND {}", caught.is_err());
}
