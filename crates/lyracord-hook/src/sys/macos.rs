//! macOS on Apple Silicon: trampolines in `MAP_JIT` memory written under the per-thread JIT write
//! protection, code pages copied and made writable with `mach_vm_protect(VM_PROT_COPY)`.

use std::ffi::c_void;

use super::{Prot, Region, SysError, System, errno};

/// The real system calls.
pub(crate) struct Native;

/// The protection [`System::protect`] sets on a code page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    /// Read-write on a private copy of the page; not executable.
    Writable,
    /// The protection the page had before.
    Restore(Prot),
}

type KernReturn = i32;
type MachPort = u32;

const KERN_SUCCESS: KernReturn = 0;
const KERN_INVALID_ADDRESS: KernReturn = 1;
const KERN_FAILURE: KernReturn = 5;
const VM_PROT_READ: i32 = 1;
const VM_PROT_WRITE: i32 = 2;
const VM_PROT_EXECUTE: i32 = 4;
const VM_PROT_COPY: i32 = 0x10;
const VM_REGION_BASIC_INFO_64: i32 = 9;

/// `vm_region_basic_info_data_64_t`, packed to 4 bytes as in `<mach/vm_region.h>`.
#[repr(C, packed(4))]
#[derive(Default)]
struct BasicInfo {
    protection: i32,
    max_protection: i32,
    inheritance: u32,
    shared: u32,
    reserved: u32,
    offset: u64,
    behavior: i32,
    user_wired_count: u16,
}

const BASIC_INFO_COUNT: u32 = (size_of::<BasicInfo>() / 4) as u32;

/// The first 19 words of `vm_region_submap_info_data_64_t`, packed to 4 bytes as in
/// `<mach/vm_region.h>`. Newer systems know more fields and fill as many as the count asks for.
#[repr(C, packed(4))]
#[derive(Default)]
struct SubmapInfo {
    protection: i32,
    max_protection: i32,
    inheritance: u32,
    offset: u64,
    user_tag: u32,
    pages_resident: u32,
    pages_shared_now_private: u32,
    pages_swapped_out: u32,
    pages_dirtied: u32,
    ref_count: u32,
    shadow_depth: u16,
    external_pager: u8,
    share_mode: u8,
    is_submap: i32,
    behavior: i32,
    object_id: u32,
    user_wired_count: u16,
    pages_reusable: u32,
    object_id_full: u64,
}

const SUBMAP_INFO_COUNT: u32 = (size_of::<SubmapInfo>() / 4) as u32;
const _: () = assert!(SUBMAP_INFO_COUNT == 19, "the layout of the system header");
/// Maps are nested two deep in practice; more than this is not a map this code understands.
const MAX_DEPTH: u32 = 16;

unsafe extern "C" {
    static mach_task_self_: MachPort;
    fn mach_vm_protect(
        task: MachPort,
        address: u64,
        size: u64,
        set_maximum: i32,
        protection: i32,
    ) -> KernReturn;
    fn mach_vm_region(
        task: MachPort,
        address: *mut u64,
        size: *mut u64,
        flavor: i32,
        info: *mut BasicInfo,
        count: *mut u32,
        object_name: *mut MachPort,
    ) -> KernReturn;
    fn mach_vm_region_recurse(
        task: MachPort,
        address: *mut u64,
        size: *mut u64,
        depth: *mut u32,
        info: *mut SubmapInfo,
        count: *mut u32,
    ) -> KernReturn;
    fn pthread_jit_write_protect_np(enabled: i32);
    fn sys_icache_invalidate(start: *mut c_void, len: usize);
}

fn task() -> MachPort {
    // SAFETY: mach_task_self_ is set by libsystem before any code of this crate runs.
    unsafe { mach_task_self_ }
}

fn flush(at: u64, len: usize) {
    // SAFETY: invalidating the instruction cache of a mapped range has no other effect.
    unsafe { sys_icache_invalidate(at as *mut c_void, len) }
}

/// Makes `MAP_JIT` memory writable for this thread until dropped, on every path.
struct JitWrites;

impl JitWrites {
    fn begin() -> Self {
        // SAFETY: switches this thread's view of MAP_JIT pages to writable and not executable.
        unsafe { pthread_jit_write_protect_np(0) };
        Self
    }
}

impl Drop for JitWrites {
    fn drop(&mut self) {
        // SAFETY: switches this thread's view of MAP_JIT pages back to executable.
        unsafe { pthread_jit_write_protect_np(1) };
    }
}

fn mach_prot(prot: Prot) -> i32 {
    let bit = |flag: u8, value: i32| if prot.0 & flag != 0 { value } else { 0 };
    bit(Prot::READ, VM_PROT_READ)
        | bit(Prot::WRITE, VM_PROT_WRITE)
        | bit(Prot::EXECUTE, VM_PROT_EXECUTE)
}

fn prot(mach: i32) -> Prot {
    let bit = |flag: i32, value: u8| if mach & flag != 0 { value } else { 0 };
    Prot(
        bit(VM_PROT_READ, Prot::READ)
            | bit(VM_PROT_WRITE, Prot::WRITE)
            | bit(VM_PROT_EXECUTE, Prot::EXECUTE),
    )
}

impl System for Native {
    fn page_size(&self) -> u64 {
        // SAFETY: sysconf has no preconditions.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        u64::try_from(size).expect("the page size is positive")
    }

    fn regions(&mut self) -> Result<Vec<Region>, SysError> {
        let mut regions = Vec::new();
        let mut address = 0;
        loop {
            let (mut size, mut info, mut count, mut object) =
                (0, BasicInfo::default(), BASIC_INFO_COUNT, 0);
            // SAFETY: every out-pointer is a local of the type and size mach_vm_region expects.
            let result = unsafe {
                mach_vm_region(
                    task(),
                    &mut address,
                    &mut size,
                    VM_REGION_BASIC_INFO_64,
                    &mut info,
                    &mut count,
                    &mut object,
                )
            };
            match result {
                KERN_SUCCESS => {}
                KERN_INVALID_ADDRESS => return Ok(regions),
                code => {
                    return Err(SysError {
                        call: "mach_vm_region",
                        code,
                    });
                }
            }
            regions.push(Region {
                start: address,
                end: address + size,
                prot: prot(info.protection),
            });
            address += size;
        }
    }

    fn map_at(&mut self, at: u64, len: u64) -> Result<bool, SysError> {
        let size = usize::try_from(len).expect("a page fits in usize");
        let protection = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC;
        // SAFETY: without MAP_FIXED the address is only a hint, so no mapping is replaced; MAP_JIT
        // memory is writable or executable per thread, never both for one thread.
        let mapped = unsafe {
            libc::mmap(
                at as *mut c_void,
                size,
                protection,
                libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT,
                -1,
                0,
            )
        };
        if mapped == libc::MAP_FAILED {
            return match errno() {
                libc::ENOMEM => Ok(false),
                code => Err(SysError { call: "mmap", code }),
            };
        }
        if mapped.addr() as u64 == at {
            return Ok(true);
        }
        // SAFETY: the mapping was just created by this call and nothing uses it.
        if unsafe { libc::munmap(mapped, size) } != 0 {
            return Err(SysError {
                call: "munmap",
                code: errno(),
            });
        }
        Ok(false)
    }

    unsafe fn unmap(&mut self, at: u64, len: u64) -> Result<(), SysError> {
        let size = usize::try_from(len).expect("a page fits in usize");
        // SAFETY: the caller guarantees the range is a trampoline page no thread runs.
        if unsafe { libc::munmap(at as *mut c_void, size) } != 0 {
            return Err(SysError {
                call: "munmap",
                code: errno(),
            });
        }
        Ok(())
    }

    unsafe fn fill_code(&mut self, at: u64, _len: u64, bytes: &[u8]) -> Result<(), SysError> {
        {
            let _writes = JitWrites::begin();
            // SAFETY: the page is our MAP_JIT page, writable for this thread inside this scope,
            // and `bytes` fits in it.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
        }
        flush(at, bytes.len());
        Ok(())
    }

    fn protection(&mut self, address: u64) -> Result<Option<Prot>, SysError> {
        let failed = |code| SysError {
            call: "mach_vm_region_recurse",
            code,
        };
        // Each round looks one level deeper into nested maps until it reaches a mapping of pages:
        // the system libraries are one nested map, whose own protection says nothing about them.
        for level in 0..MAX_DEPTH {
            let (mut start, mut size, mut depth) = (address, 0, level);
            let (mut info, mut count) = (SubmapInfo::default(), SUBMAP_INFO_COUNT);
            // SAFETY: every out-pointer is a local of the type and size the call expects.
            let result = unsafe {
                mach_vm_region_recurse(
                    task(),
                    &mut start,
                    &mut size,
                    &mut depth,
                    &mut info,
                    &mut count,
                )
            };
            match result {
                KERN_SUCCESS if start > address => return Ok(None),
                KERN_SUCCESS if info.is_submap == 0 => return Ok(Some(prot(info.protection))),
                KERN_SUCCESS => {}
                KERN_INVALID_ADDRESS => return Ok(None),
                code => return Err(failed(code)),
            }
        }
        Err(failed(KERN_FAILURE))
    }

    unsafe fn protect(&mut self, at: u64, len: u64, access: Access) -> Result<(), SysError> {
        let protection = match access {
            Access::Writable => VM_PROT_READ | VM_PROT_WRITE | VM_PROT_COPY,
            Access::Restore(prot) => mach_prot(prot),
        };
        // SAFETY: the caller guarantees no thread runs code in the page while it is writable.
        let result = unsafe { mach_vm_protect(task(), at, len, 0, protection) };
        if result != KERN_SUCCESS {
            return Err(SysError {
                call: "mach_vm_protect",
                code: result,
            });
        }
        Ok(())
    }

    unsafe fn store(&mut self, at: u64, bytes: &[u8]) {
        // SAFETY: the caller made the range writable and no thread runs it.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
        flush(at, bytes.len());
    }
}
