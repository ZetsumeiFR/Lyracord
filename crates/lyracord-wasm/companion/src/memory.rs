//! Tells the helper's own memory limit apart from a system that has no memory left.
//!
//! Both make an allocation fail. Only the first is the plugin's fault and would happen again.
use crate::wire;
use std::{
    alloc::{GlobalAlloc, Layout, System},
    ptr,
};

struct Limited;
#[global_allocator]
static ALLOCATOR: Limited = Limited;

/// The least that the system allocator asks for when it runs out.
const LEAST: usize = 1 << 20;

/// Whether the address space, which `RLIMIT_AS` bounds, has no room for `size` more bytes. The
/// probe reserves addresses without any memory, so a shortage in the system does not matter.
fn is_over_limit(size: usize) -> bool {
    // SAFETY: a new private mapping without access touches no existing memory, and exactly
    // this mapping is removed again.
    unsafe {
        let size = size.max(LEAST);
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE;
        let probe = libc::mmap(ptr::null_mut(), size, libc::PROT_NONE, flags, -1, 0);
        if probe == libc::MAP_FAILED {
            return std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOMEM);
        }
        libc::munmap(probe, size);
        false
    }
}

/// Ends the process when an allocation failed because of the limit. Otherwise the caller
/// handles the failure, which nobody can blame on the plugin.
fn checked(memory: *mut u8, size: usize) -> *mut u8 {
    if memory.is_null() && is_over_limit(size) {
        // SAFETY: ends the process at once and runs nothing that could allocate.
        unsafe { libc::_exit(wire::RESOURCES) }
    }
    memory
}

// SAFETY: every call goes to the system allocator with the caller's own arguments, and its
// answer is passed on unchanged.
unsafe impl GlobalAlloc for Limited {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        checked(unsafe { System.alloc(layout) }, layout.size())
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        checked(unsafe { System.alloc_zeroed(layout) }, layout.size())
    }
    unsafe fn realloc(&self, memory: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        checked(unsafe { System.realloc(memory, layout, size) }, size)
    }
    unsafe fn dealloc(&self, memory: *mut u8, layout: Layout) {
        unsafe { System.dealloc(memory, layout) }
    }
}

#[test]
fn only_the_own_limit_counts_as_the_plugins_fault() {
    use rustix::process::{Resource, Rlimit, setrlimit};
    const KEY: &str = "LYRACORD_TEST_MEMORY_CHILD";
    const NAME: &str = "memory::only_the_own_limit_counts_as_the_plugins_fault";
    if let Some(kind) = std::env::var_os(KEY) {
        // A data limit refuses memory but not addresses, like a system that has none left.
        let resource = if kind == "own" {
            Resource::As
        } else {
            Resource::Data
        };
        let limit = Some(wire::MEMORY);
        let limit = Rlimit {
            current: limit,
            maximum: limit,
        };
        setrlimit(resource, limit).unwrap();
        let mut kept = Vec::new();
        for _ in 0..64 {
            // Only reserved: the test never uses this much memory.
            let mut block = Vec::<u8>::new();
            if block.try_reserve_exact(16 << 20).is_err() {
                std::process::exit(0)
            }
            kept.push(block);
        }
        std::process::exit(99)
    }
    for (kind, code) in [("own", wire::RESOURCES), ("system", 0)] {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", NAME])
            .env(KEY, kind)
            .output()
            .unwrap();
        assert_eq!(child.status.code(), Some(code), "{kind}");
    }
}
