//! A failure at any one system call leaves the state from before the call: install leaves the
//! function and the address space as they were, remove leaves the hook working. After every call,
//! failed runs included, no memory is writable and executable.

use super::fixtures::{self, all};
use super::{install, remove, use_trampoline};
use crate::HookError;
use crate::sys::{Native, Prot, Region, SysError, System};

/// One system call of a run: its kind and how many calls of that kind came before, plus one.
type Call = (&'static str, usize);

/// The real system calls, except that `fail` fails. Records the calls and the mapped pages.
struct Faulty {
    fail: Option<Call>,
    calls: Vec<Call>,
    mapped: Vec<u64>,
    released: Vec<u64>,
}

impl Faulty {
    fn failing(fail: Option<Call>) -> Self {
        Self {
            fail,
            calls: Vec::new(),
            mapped: Vec::new(),
            released: Vec::new(),
        }
    }

    fn step(&mut self, kind: &'static str) -> Result<(), SysError> {
        let nth = self.calls.iter().filter(|(seen, _)| *seen == kind).count() + 1;
        self.calls.push((kind, nth));
        if self.fail == Some((kind, nth)) {
            Err(SysError {
                call: "injected",
                code: -1,
            })
        } else {
            Ok(())
        }
    }

    /// Fails the test when memory is writable and executable right after `call`. macOS reports
    /// `MAP_JIT` pages as both and separates the two per thread, which `tests/hook/protection.rs`
    /// checks; there only the page of the hooked function is looked at.
    fn check_protections(&self, call: &str) {
        let function = all::lhf_plain().address() as u64;
        for region in Native.regions().expect("the regions are readable") {
            let watched =
                cfg!(target_os = "linux") || (region.start <= function && function < region.end);
            let both = Prot::WRITE | Prot::EXECUTE;
            assert!(
                !watched || region.prot.0 & both != both,
                "writable and executable after {call}: {region:x?}"
            );
        }
    }

    /// The calls of a run to fail one at a time. How many places a run tries for its trampoline
    /// depends on the address space, so only the first placement attempt is failed.
    fn sites(&self) -> Vec<Call> {
        let first_try = |&(kind, nth): &Call| kind != "map_at" || nth == 1;
        self.calls.iter().copied().filter(first_try).collect()
    }
}

impl System for Faulty {
    fn page_size(&self) -> u64 {
        Native.page_size()
    }

    fn regions(&mut self) -> Result<Vec<Region>, SysError> {
        self.step("regions")?;
        Native.regions()
    }

    fn map_at(&mut self, at: u64, len: u64) -> Result<bool, SysError> {
        self.step("map_at")?;
        let mapped = Native.map_at(at, len)?;
        if mapped {
            self.mapped.push(at);
        }
        self.check_protections("map_at");
        Ok(mapped)
    }

    unsafe fn unmap(&mut self, at: u64, len: u64) -> Result<(), SysError> {
        self.step("unmap")?;
        // SAFETY: forwarded with the caller's guarantees.
        unsafe { Native.unmap(at, len) }?;
        self.released.push(at);
        Ok(())
    }

    unsafe fn fill_code(&mut self, at: u64, len: u64, bytes: &[u8]) -> Result<(), SysError> {
        self.step("fill_code")?;
        // SAFETY: forwarded with the caller's guarantees.
        let filled = unsafe { Native.fill_code(at, len, bytes) };
        self.check_protections("fill_code");
        filled
    }

    #[cfg(target_os = "linux")]
    unsafe fn overwrite(&mut self, at: u64, bytes: &[u8]) -> Result<(), SysError> {
        self.step("overwrite")?;
        // SAFETY: forwarded with the caller's guarantees.
        let written = unsafe { Native.overwrite(at, bytes) };
        self.check_protections("overwrite");
        written
    }

    #[cfg(target_os = "macos")]
    fn protection(&mut self, address: u64) -> Result<Option<Prot>, SysError> {
        self.step("protection")?;
        Native.protection(address)
    }

    #[cfg(target_os = "macos")]
    unsafe fn protect(
        &mut self,
        at: u64,
        len: u64,
        access: crate::sys::Access,
    ) -> Result<(), SysError> {
        self.step("protect")?;
        // SAFETY: forwarded with the caller's guarantees.
        let changed = unsafe { Native.protect(at, len, access) };
        self.check_protections("protect");
        changed
    }

    #[cfg(target_os = "macos")]
    unsafe fn store(&mut self, at: u64, bytes: &[u8]) {
        // SAFETY: forwarded with the caller's guarantees.
        unsafe { Native.store(at, bytes) }
    }
}

fn injected(result: &Result<(), HookError>) -> bool {
    *result
        == Err(HookError::System {
            call: "injected",
            code: -1,
        })
}

#[test]
fn failure_at_each_system_call_of_install_leaves_the_function_unchanged() {
    let fixture = all::lhf_plain();
    let _code = fixtures::lock();
    let before = fixture.code();
    let mut counting = Faulty::failing(None);
    let hook = install(&mut counting, fixture).expect("the hook installs");
    remove(&mut Native, &hook).expect("the hook is removed");
    for fail_at in counting.sites() {
        let mut faulty = Faulty::failing(Some(fail_at));
        let result = install(&mut faulty, fixture).map(|hook| {
            remove(&mut Native, &hook).expect("an unexpected hook is removed");
        });
        assert!(injected(&result), "call {fail_at:?}: {result:?}");
        assert_eq!(
            fixture.code(),
            before,
            "call {fail_at:?}: the bytes are unchanged"
        );
        assert_eq!(
            faulty.mapped, faulty.released,
            "call {fail_at:?}: every mapped page is released"
        );
        assert_eq!(
            (fixture.function)(1),
            8,
            "call {fail_at:?}: the function runs unhooked"
        );
    }
}

#[test]
fn failure_at_each_system_call_of_remove_keeps_the_hook() {
    let fixture = all::lhf_plain();
    let _code = fixtures::lock();
    let before = fixture.code();
    let hook = install(&mut Native, fixture).expect("the hook installs");
    let mut counting = Faulty::failing(None);
    remove(&mut counting, &hook).expect("the hook is removed");
    for fail_at in counting.sites() {
        let hook = install(&mut Native, fixture).expect("the hook installs");
        use_trampoline(&hook);
        let patched = fixture.code();
        let result = remove(&mut Faulty::failing(Some(fail_at)), &hook);
        assert!(injected(&result), "call {fail_at:?}: {result:?}");
        assert_eq!(
            fixture.code(),
            patched,
            "call {fail_at:?}: the patch is still in place"
        );
        assert_eq!(
            (fixture.function)(1),
            1008,
            "call {fail_at:?}: the hook still runs"
        );
        remove(&mut Native, &hook).expect("the hook is removed after the failure");
        assert_eq!(
            fixture.code(),
            before,
            "call {fail_at:?}: the bytes are back"
        );
    }
}

/// The protection of the mapping that holds `address`.
fn protection(address: u64) -> Prot {
    let regions = Native.regions().expect("the regions are readable");
    let holds = |region: &&Region| region.start <= address && address < region.end;
    regions
        .iter()
        .find(holds)
        .expect("the address is mapped")
        .prot
}

#[test]
fn code_keeps_its_protection_and_the_trampoline_is_not_writable() {
    let fixture = all::lhf_plain();
    let _code = fixtures::lock();
    let at = fixture.address() as u64;
    let executable = Prot(Prot::READ | Prot::EXECUTE);
    assert_eq!(protection(at), executable, "before");
    let hook = install(&mut Native, fixture).expect("the hook installs");
    assert_eq!(protection(at), executable, "while hooked");
    if cfg!(target_os = "linux") {
        assert_eq!(protection(hook.trampoline()), executable, "the trampoline");
    }
    remove(&mut Native, &hook).expect("the hook is removed");
    assert_eq!(protection(at), executable, "after removal");
}

#[test]
fn removal_is_refused_when_the_patch_was_overwritten() {
    let fixture = all::lhf_plain();
    let _code = fixtures::lock();
    let before = fixture.code();
    let hook = install(&mut Native, fixture).expect("the hook installs");
    let patched = fixture.code();
    let at = fixture.address() as u64;
    // SAFETY: rewrites the fixture's own first bytes while no other thread runs it.
    unsafe { crate::engine::write_code(&mut Native, at, &before[..5], &patched[..5]) }
        .expect("someone else rewrites the entry");
    assert_eq!(remove(&mut Native, &hook), Err(HookError::Overwritten));
    assert_eq!(
        fixture.code(),
        before,
        "the foreign bytes are left as they are"
    );
    // SAFETY: puts the hook's own bytes back so that it can be removed.
    unsafe { crate::engine::write_code(&mut Native, at, &patched[..5], &before[..5]) }
        .expect("the patch is put back");
    remove(&mut Native, &hook).expect("the hook is removed");
    assert_eq!(fixture.code(), before);
}
