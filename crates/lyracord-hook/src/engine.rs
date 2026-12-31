//! Installs and removes hooks through a [`System`], keeping a registry of the bytes hooks own.

use std::ops::Range;
use std::sync::{Mutex, PoisonError};

use crate::HookError;
use crate::isa;
use crate::near::candidates;
use crate::plan::{Placement, Window, offset};
use crate::sys::{self, Prot, Region, System};

/// What to hook: a function's code and the detour that replaces it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Request<'a> {
    pub target: u64,
    pub len: usize,
    pub detour: u64,
    /// Addresses code outside the function jumps to.
    pub outside: &'a [usize],
}

/// An installed hook.
#[derive(Debug)]
pub(crate) struct Installed {
    patch_at: u64,
    original: Vec<u8>,
    patch: Vec<u8>,
    page: u64,
    page_len: u64,
    trampoline: u64,
    span: Range<u64>,
}

impl Installed {
    pub(crate) fn trampoline(&self) -> u64 {
        self.trampoline
    }
}

/// Bytes each installed hook relies on: its landing pad, its patch and the bytes it moved.
static HOOKED: Mutex<Vec<Range<u64>>> = Mutex::new(Vec::new());

/// # Safety
///
/// As for [`Hook::install`](crate::Hook::install).
pub(crate) unsafe fn install<S: System>(
    system: &mut S,
    request: Request<'_>,
) -> Result<Installed, HookError> {
    let mut hooked = HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
    let function = request.target..request.target + request.len as u64;
    if hooked
        .iter()
        .any(|span| span.start < function.end && function.start < span.end)
    {
        return Err(HookError::AlreadyHooked);
    }
    let page_len = system.page_size();
    // SAFETY: the caller guarantees the function's bytes are mapped and readable.
    let code = unsafe { sys::read(request.target, request.len) };
    let entry = isa::prepare(&code, request.target, page_len)?;
    let replaced = request.target..request.target + (entry.keep + isa::PATCH_LEN) as u64;
    if let Some(&to) = request
        .outside
        .iter()
        .find(|&&to| replaced.contains(&(to as u64)))
    {
        return Err(HookError::OutsideJump {
            to: offset(request.target, to as u64),
        });
    }
    let regions = system.regions()?;
    for &address in request.outside {
        if !is_code(system, &regions, address as u64)? {
            return Err(HookError::OutsideAddress { address });
        }
    }
    let page = place(system, &regions, entry.window, request.target)?;
    let placement = Placement {
        pc: request.target,
        page,
        detour: request.detour,
    };
    let built = isa::build(&entry, placement).and_then(|built| {
        // SAFETY: the page was mapped for this hook just now and nothing runs it.
        unsafe { system.fill_code(page, page_len, &built.bytes) }?;
        Ok(built)
    });
    let built = match built {
        Ok(built) => built,
        Err(error) => return Err(release(system, (page, page_len), error)),
    };
    let patch_at = request.target + entry.keep as u64;
    let original = code[entry.keep..entry.keep + built.patch.len()].to_vec();
    // SAFETY: the caller guarantees no other thread runs the function during the call.
    if let Err(error) = unsafe { write_code(system, patch_at, &built.patch, &original) } {
        return Err(release(system, (page, page_len), error));
    }
    let span = request.target..request.target + (entry.keep + entry.moved_len) as u64;
    hooked.push(span.clone());
    let trampoline = page + built.trampoline as u64;
    Ok(Installed {
        patch_at,
        original,
        patch: built.patch,
        page,
        page_len,
        trampoline,
        span,
    })
}

/// # Safety
///
/// As for [`Hook::remove`](crate::Hook::remove).
pub(crate) unsafe fn remove<S: System>(system: &mut S, hook: &Installed) -> Result<(), HookError> {
    let mut hooked = HOOKED.lock().unwrap_or_else(PoisonError::into_inner);
    // SAFETY: the patch lies in the hooked function, which stays mapped.
    if unsafe { sys::read(hook.patch_at, hook.patch.len()) } != hook.patch {
        return Err(HookError::Overwritten);
    }
    // SAFETY: the caller guarantees no thread runs these bytes during the call.
    unsafe { write_code(system, hook.patch_at, &hook.original, &hook.patch) }?;
    // SAFETY: the caller guarantees no thread runs or will call the trampoline.
    if let Err(error) = unsafe { system.unmap(hook.page, hook.page_len) } {
        // Put the patch back: the hook stays as it was before the call.
        // SAFETY: as above.
        let rollback = unsafe { write_code(system, hook.patch_at, &hook.patch, &hook.original) };
        return Err(rollback.err().unwrap_or(error.into()));
    }
    hooked.retain(|span| *span != hook.span);
    Ok(())
}

/// Whether `address` lies in executable memory; `regions` are in address order.
#[cfg(target_os = "linux")]
fn is_code<S: System>(_: &mut S, regions: &[Region], address: u64) -> Result<bool, HookError> {
    let next = regions.partition_point(|region| region.end <= address);
    Ok(regions
        .get(next)
        .is_some_and(|region| region.start <= address && region.prot.0 & Prot::EXECUTE != 0))
}

/// Whether `address` lies in executable memory, asked for its own page: the regions do not tell
/// for system libraries.
#[cfg(target_os = "macos")]
fn is_code<S: System>(system: &mut S, _: &[Region], address: u64) -> Result<bool, HookError> {
    let prot = system.protection(address)?;
    Ok(prot.is_some_and(|prot| prot.0 & Prot::EXECUTE != 0))
}

/// Maps a page for the trampoline at the nearest free place in `window`.
fn place<S: System>(
    system: &mut S,
    regions: &[Region],
    window: Window,
    near: u64,
) -> Result<u64, HookError> {
    let page_len = system.page_size();
    for at in candidates(regions, window, page_len, near) {
        if system.map_at(at, page_len)? {
            return Ok(at);
        }
    }
    Err(HookError::NoNearMemory)
}

/// Unmaps an abandoned trampoline page and returns `error`, or the unmap's own error when the
/// page could not be released.
fn release<S: System>(system: &mut S, (page, len): (u64, u64), error: HookError) -> HookError {
    // SAFETY: the page belongs to the hook being abandoned and nothing runs it.
    match unsafe { system.unmap(page, len) } {
        Ok(()) => error,
        Err(unmap) => unmap.into(),
    }
}

/// Replaces the code `old` at `at` with `new`.
///
/// # Safety
///
/// `[at, at + new.len())` is mapped code that no thread runs during the call.
#[cfg(target_os = "linux")]
pub(crate) unsafe fn write_code<S: System>(
    system: &mut S,
    at: u64,
    new: &[u8],
    _old: &[u8],
) -> Result<(), HookError> {
    // SAFETY: forwarded from the caller.
    Ok(unsafe { system.overwrite(at, new) }?)
}

/// Replaces the code `old` at `at` with `new`: makes a private writable copy of its page, stores,
/// and restores the page's protection. On a failed restore the old bytes go back first.
///
/// # Safety
///
/// `[at, at + new.len())` is mapped code in one page that no thread runs during the call, and
/// the page holds none of the code this function runs.
#[cfg(target_os = "macos")]
pub(crate) unsafe fn write_code<S: System>(
    system: &mut S,
    at: u64,
    new: &[u8],
    old: &[u8],
) -> Result<(), HookError> {
    use crate::sys::Access;
    let page_len = system.page_size();
    let page = at & !(page_len - 1);
    let prot = system.protection(page)?.ok_or(HookError::System {
        call: "mach_vm_region_recurse",
        code: 1,
    })?;
    // SAFETY: forwarded from the caller; the page is not executable until restored below.
    unsafe { system.protect(page, page_len, Access::Writable) }?;
    // SAFETY: the page is now writable and no thread runs it.
    unsafe { system.store(at, new) };
    // SAFETY: as above.
    if let Err(error) = unsafe { system.protect(page, page_len, Access::Restore(prot)) } {
        // SAFETY: the page is still writable, since restoring its protection failed.
        unsafe { system.store(at, old) };
        // SAFETY: as above.
        return Err(
            match unsafe { system.protect(page, page_len, Access::Restore(prot)) } {
                Ok(()) => error.into(),
                Err(again) => HookError::ProtectionLost {
                    call: again.call,
                    code: again.code,
                },
            },
        );
    }
    Ok(())
}
