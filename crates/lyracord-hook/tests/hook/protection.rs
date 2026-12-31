//! A trampoline is executable and, for the thread that wrote it, not writable: a store to it
//! faults. On macOS this is the only view of the `MAP_JIT` write protection a test can get.

use std::os::unix::process::ExitStatusExt;

use lyracord_hook::Hook;

use crate::fixtures::{self, Unary, all};
use crate::{child, target};

#[test]
fn store_to_an_installed_trampoline_faults() {
    let output = child::run("protection::store_child");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("STORING"), "the hook ran first: {stdout}");
    assert!(!stdout.contains("STORED"), "the store faulted: {stdout}");
    let signal = output.status.signal();
    assert!(
        matches!(signal, Some(libc::SIGSEGV | libc::SIGBUS)),
        "{}",
        output.status
    );
}

#[test]
#[ignore = "run in a child process by store_to_an_installed_trampoline_faults"]
fn store_child() {
    if !child::is_child() {
        return;
    }
    let fixture = all::lhf_plain();
    let _code = fixtures::lock();
    let detour: Unary = fixtures::plus_thousand;
    // SAFETY: one whole function; this child process runs only this test.
    let hook = unsafe { Hook::install(target(fixture.function, fixture.len), detour) }
        .expect("the hook installs");
    let trampoline = hook.original() as usize;
    fixtures::set_original(trampoline);
    assert_eq!((fixture.function)(1), 1008);
    println!("STORING");
    // SAFETY: the page is mapped; the store is expected to fault, which ends this child process.
    unsafe { (trampoline as *mut u8).write_volatile(0) };
    println!("STORED");
}
