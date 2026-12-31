//! Trampoline placement: refused when nothing is in reach, correct at the far edge of reach,
//! where arm64 needs the absolute forms of its relocated instructions.

use super::fixtures::{self, all};
use super::{install, remove, request, use_trampoline};
use crate::HookError;
use crate::isa::REACH;
use crate::sys::{Native, Region, SysError, System};

/// The real system calls, but a place for a trampoline is taken unless `allowed(distance)`.
struct Placed {
    target: u64,
    allowed: fn(u64) -> bool,
    placed: Option<u64>,
}

impl System for Placed {
    fn page_size(&self) -> u64 {
        Native.page_size()
    }

    fn regions(&mut self) -> Result<Vec<Region>, SysError> {
        Native.regions()
    }

    fn map_at(&mut self, at: u64, len: u64) -> Result<bool, SysError> {
        if !(self.allowed)(at.abs_diff(self.target)) {
            return Ok(false);
        }
        let mapped = Native.map_at(at, len)?;
        if mapped {
            self.placed = Some(at);
        }
        Ok(mapped)
    }

    unsafe fn unmap(&mut self, at: u64, len: u64) -> Result<(), SysError> {
        // SAFETY: forwarded with the caller's guarantees.
        unsafe { Native.unmap(at, len) }
    }

    unsafe fn fill_code(&mut self, at: u64, len: u64, bytes: &[u8]) -> Result<(), SysError> {
        // SAFETY: forwarded with the caller's guarantees.
        unsafe { Native.fill_code(at, len, bytes) }
    }

    #[cfg(target_os = "linux")]
    unsafe fn overwrite(&mut self, at: u64, bytes: &[u8]) -> Result<(), SysError> {
        // SAFETY: forwarded with the caller's guarantees.
        unsafe { Native.overwrite(at, bytes) }
    }

    #[cfg(target_os = "macos")]
    fn protection(&mut self, address: u64) -> Result<Option<crate::sys::Prot>, SysError> {
        Native.protection(address)
    }

    #[cfg(target_os = "macos")]
    unsafe fn protect(
        &mut self,
        at: u64,
        len: u64,
        access: crate::sys::Access,
    ) -> Result<(), SysError> {
        // SAFETY: forwarded with the caller's guarantees.
        unsafe { Native.protect(at, len, access) }
    }

    #[cfg(target_os = "macos")]
    unsafe fn store(&mut self, at: u64, bytes: &[u8]) {
        // SAFETY: forwarded with the caller's guarantees.
        unsafe { Native.store(at, bytes) }
    }
}

/// Distances from the reach limit that still count as the far edge.
const EDGE: u64 = 32 << 20;

#[test]
fn no_free_memory_in_reach_is_refused_without_changes() {
    let fixture = all::lhf_plain();
    let _code = fixtures::lock();
    let before = fixture.code();
    let mut nowhere = Placed {
        target: request(fixture).target,
        allowed: |_| false,
        placed: None,
    };
    assert_eq!(
        install(&mut nowhere, fixture).err(),
        Some(HookError::NoNearMemory)
    );
    assert_eq!(fixture.code(), before);
}

#[test]
fn every_form_works_with_the_trampoline_at_the_edge_of_reach() {
    let _code = fixtures::lock();
    for fixture in fixtures::forms() {
        let before = fixture.code();
        let target = request(fixture).target;
        let mut far = Placed {
            target,
            allowed: |distance| distance > REACH - EDGE,
            placed: None,
        };
        let hook = install(&mut far, fixture).expect("the hook installs far away");
        let placed = far.placed.expect("a page was mapped");
        assert!(
            placed.abs_diff(target) < REACH,
            "{placed:#x} is in reach of {target:#x}"
        );
        use_trampoline(&hook);
        for x in [0, 1, 8, 9, 12345] {
            assert_eq!(
                (fixture.function)(x),
                (fixture.expected)(x).wrapping_add(1000),
                "{target:#x}: {x}"
            );
        }
        remove(&mut Native, &hook).expect("the hook is removed");
        assert_eq!(fixture.code(), before, "{target:#x}: the bytes are back");
    }
}

#[test]
fn every_form_works_with_the_trampoline_as_near_as_possible() {
    let _code = fixtures::lock();
    for fixture in fixtures::forms() {
        super::round_trip(fixture);
    }
}
