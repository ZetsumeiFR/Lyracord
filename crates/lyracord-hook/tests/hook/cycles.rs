//! Repeated installs, neighbouring hooks and the release of trampoline memory.

use lyracord_hook::Hook;

use crate::fixtures::{self, Unary, UnaryOriginal, all};
use crate::mappings::{Mappings, threads, trampolines};
use crate::{abort_on_unwind, child, target};

fn page_size() -> usize {
    // SAFETY: sysconf has no preconditions.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    usize::try_from(size).expect("a positive page size")
}

/// Whether the page holding `address` is mapped: msync fails with ENOMEM on unmapped memory on
/// both Linux and macOS.
fn mapped(address: usize) -> bool {
    let page = page_size();
    // SAFETY: an asynchronous msync of an anonymous page only checks the mapping.
    unsafe { libc::msync((address & !(page - 1)) as *mut _, page, libc::MS_ASYNC) == 0 }
}

/// The cycles run in a process of their own. The address of a released trampoline is free, so in
/// this process another test could map memory there before it is looked at.
#[test]
fn thousand_install_and_remove_cycles_release_every_trampoline() {
    let output = child::run_alone();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("RELEASED ALL"),
        "{}: {stdout}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The child half of the test above.
pub fn cycles() {
    assert_eq!(threads(), 1, "nothing else runs that could map memory");
    let fixture = all::lhf_plain();
    let _code = fixtures::lock();
    let before = fixture.code();
    let at_start = trampolines();
    let detour: Unary = fixtures::plus_thousand;
    for cycle in 0..1000 {
        // SAFETY: one whole function, kept off other test threads by the code lock.
        let hook = unsafe { Hook::install(target(fixture.function, fixture.len), detour) }
            .unwrap_or_else(|error| panic!("cycle {cycle}: {error}"));
        let trampoline = hook.original() as usize;
        fixtures::set_original(hook.original() as usize);
        assert_eq!((fixture.function)(cycle), cycle + 1007);
        assert!(
            mapped(trampoline),
            "cycle {cycle}: the trampoline is mapped while hooked"
        );
        if cycle == 0 {
            // Proves that the count at the end would see a trampoline that is left.
            let one_more = Mappings {
                count: at_start.count + 1,
                bytes: at_start.bytes + page_size(),
            };
            assert_eq!(trampolines(), one_more, "one trampoline is mapped");
        }
        // SAFETY: no thread is inside the trampoline or will call it again.
        unsafe { hook.remove() }
            .unwrap_or_else(|refusal| panic!("cycle {cycle}: {}", refusal.error));
        assert!(
            !mapped(trampoline),
            "cycle {cycle}: the trampoline page is released"
        );
        assert_eq!(fixture.code(), before, "cycle {cycle}: the bytes are back");
    }
    assert_eq!(trampolines(), at_start, "no trampoline is left mapped");
    assert_eq!(threads(), 1, "still nothing else runs");
    println!("RELEASED ALL");
}

static ORIGINAL_B: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

extern "C" fn plus_two_thousand(x: u64) -> u64 {
    let address = ORIGINAL_B.load(std::sync::atomic::Ordering::SeqCst);
    // SAFETY: the test stores the second hook's trampoline before calling its target.
    let original = unsafe { std::mem::transmute::<usize, UnaryOriginal>(address) };
    abort_on_unwind(|| original(x)) + 2000
}

#[test]
fn neighbouring_functions_are_hooked_together_and_removed_in_either_order() {
    let (a, b) = (all::lhf_neighbor_a(), all::lhf_neighbor_b());
    assert_eq!(
        a.address() + a.len,
        b.address(),
        "the fixtures are adjacent"
    );
    let _code = fixtures::lock();
    let (before_a, before_b) = (a.code(), b.code());
    for remove_a_first in [true, false] {
        let first: Unary = fixtures::plus_thousand;
        let second: Unary = plus_two_thousand;
        // SAFETY: two whole functions, kept off other test threads by the code lock.
        let hook_a = unsafe { Hook::install(target(a.function, a.len), first) }.expect("a");
        // SAFETY: as above.
        let hook_b = unsafe { Hook::install(target(b.function, b.len), second) }.expect("b");
        fixtures::set_original(hook_a.original() as usize);
        ORIGINAL_B.store(
            hook_b.original() as usize,
            std::sync::atomic::Ordering::SeqCst,
        );
        assert_eq!(((a.function)(1), (b.function)(1)), (1012, 2013));
        // SAFETY: no thread is inside either trampoline or will call it again.
        let removed = unsafe {
            if remove_a_first {
                hook_a
                    .remove()
                    .map_err(|r| r.error)
                    .and(hook_b.remove().map_err(|r| r.error))
            } else {
                hook_b
                    .remove()
                    .map_err(|r| r.error)
                    .and(hook_a.remove().map_err(|r| r.error))
            }
        };
        removed.expect("both hooks are removed");
        assert_eq!((a.code(), b.code()), (before_a.clone(), before_b.clone()));
        assert_eq!(((a.function)(1), (b.function)(1)), (12, 13));
    }
}
