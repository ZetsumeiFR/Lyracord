//! Inline hooks for x86_64 Linux and arm64 macOS.
//!
//! [`Hook::install`] replaces the first instructions of a function with a jump to a detour and
//! moves them into a trampoline. [`Hook::original`] returns the trampoline, through which the
//! detour calls the function as it was, with the same calling convention: arguments in registers
//! and on the stack, large returns through memory, vector registers and stack alignment are all
//! left as the caller set them. [`Hook::remove`] puts the original bytes back.
//!
//! # When to install
//!
//! Install at start, before any other thread exists. Patching is not atomic for other threads, and
//! on macOS the whole page being patched (16 KiB) is briefly not executable, so a thread or a
//! signal handler running any function in that page would crash, not only one running the target.
//! The same holds for removal.
//!
//! # What is moved, and what is refused
//!
//! Whole instructions move, never parts of one. Those that depend on their own address are
//! rewritten for the trampoline: on x86_64 RIP-relative operands, short and near branches and
//! calls; on arm64 ADR, ADRP, literal loads, B, BL, BLR, B.cond, CBZ, CBNZ, TBZ and TBNZ, in an
//! absolute form when the trampoline is out of their reach. A moved call gets the original return
//! address, so the callee returns into the function itself. `endbr64` and arm64 BTI landing pads
//! stay at the entry; PACIASP and PACIBSP move with the frame they sign.
//!
//! The engine reads the `len` bytes of the function and refuses, without changing a byte, when the
//! function is too short, a direct branch in those bytes leads into the replaced bytes or back to
//! the entry, an instruction cannot be moved safely or decoded, the bytes are already hooked, or no
//! free memory is in reach for the trampoline. See [`HookError`].
//!
//! It cannot see code outside those bytes. Compilers split functions, so a separate cold part may
//! jump back near the entry, and hand-written code may enter a neighbour behind its first
//! instructions. Such a jump into the replaced bytes would land in the middle of the hook's own
//! jump. The caller therefore searches the image for them and names what it found with
//! [`OutsideJumps`]; the engine refuses when one leads into the replaced bytes. Computed jumps
//! inside the function are the caller's to check as well.
//!
//! # Unwinding
//!
//! No unwind may reach the end of a detour. Hooks take only `extern "C"` function pointers (see
//! [`Function`]), and Rust defines what happens there for one case only: a panic raised by the
//! detour's own copy of the standard library aborts the process. A panic of the client's copy and a
//! C++ exception are undefined behavior there.
//!
//! A detour therefore calls the original through [`abort_on_unwind`], which aborts the process as
//! soon as the original unwinds, whatever the unwind is, before it can reach the end of the detour.
//! [`Hook::original`] returns an `extern "C-unwind"` function to make that possible: turned into an
//! `extern "C"` pointer, unwinding out of it would be undefined behavior before the guard sees it. A
//! detour that is not written in Rust has to stop an unwind with its own means.
//!
//! `catch_unwind` is no way out: a client has its own copy of the standard library, whose panics
//! another copy cannot catch reliably. A panic the client itself would have caught further up ends
//! the process once the function is hooked, so do not hook a function whose panics the client is
//! known to catch.
//!
//! # Memory
//!
//! Memory is never writable and executable at once. Trampolines are written to a fresh page that
//! then becomes executable (on macOS a `MAP_JIT` page under the per-thread write protection). On
//! Linux code is patched through `/proc/self/mem`, so its page stays executable and keeps its
//! protection. On macOS the code page is made a private writable copy with
//! `mach_vm_protect(VM_PROT_COPY)`, written, its instruction cache flushed, and its protection
//! restored. The code of this crate must therefore not share a page with a target.
//!
//! On macOS a function of a system library is refused with [`HookError::NoNearMemory`]: the
//! libraries fill gigabytes of address space without a free page, and a trampoline has to be within
//! 128 MiB. Calls of the client into such a library have to be redirected on the client's side.

#![allow(unsafe_code)]

#[cfg(not(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
compile_error!("lyracord-hook supports Linux on x86_64 and macOS on arm64");

const _: () = assert!(usize::BITS == 64, "addresses are 64-bit");

#[cfg(any(target_arch = "aarch64", test))]
mod arm64;
mod engine;
mod error;
mod function;
mod near;
mod plan;
mod sys;
#[cfg(test)]
mod tests;
mod unwind;
#[cfg(any(target_arch = "x86_64", test))]
mod x86;

#[cfg(target_arch = "aarch64")]
use arm64 as isa;
#[cfg(target_arch = "x86_64")]
use x86 as isa;

use std::fmt;

pub use error::HookError;
pub use function::Function;
pub use unwind::abort_on_unwind;

/// The jumps from code outside a function into it, as found by searching the image that holds it.
///
/// There is no other way to describe a [`Target`], so the search cannot be forgotten: the caller
/// states with `unsafe` that it was done.
#[derive(Clone, Copy, Debug)]
pub struct OutsideJumps<'a> {
    targets: &'a [usize],
}

impl<'a> OutsideJumps<'a> {
    /// `targets` are absolute addresses in the running process: the address in the image file plus
    /// the image's load address. **Addresses relative to the image match nothing and look like a
    /// clean search.** [`Hook::install`] refuses a list with an address outside executable memory
    /// ([`HookError::OutsideAddress`]), which finds most such lists but not one whose wrong
    /// addresses happen to lie in executable memory, as constants do on macOS.
    ///
    /// Absolute addresses that are not in the replaced bytes do no harm, so one list may serve a
    /// whole image. Passing `&[]` states that the search found none.
    ///
    /// The entry itself belongs in the list only when a separate part of the same function jumps
    /// back to it, which would run the detour in the middle of a call; the hook is then refused.
    /// Calls and tail jumps from other functions to the entry are what a hook redirects: leave
    /// them out.
    ///
    /// # Safety
    ///
    /// Every image that can jump into the function was searched, including separate cold parts of
    /// the function, and `targets` holds the absolute address of every place behind the entry that
    /// code outside the function's `len` bytes jumps to, calls or takes as a code address. It also
    /// holds every address a computed jump inside the function, such as a jump table, can lead to in its first
    /// 9 bytes. Leaving one out makes [`Hook::install`] undefined behavior.
    pub const unsafe fn searched(targets: &'a [usize]) -> Self {
        Self { targets }
    }
}

/// A function to hook: its entry, the length of its machine code and the jumps into it from outside.
#[derive(Clone, Copy, Debug)]
pub struct Target<'a, F> {
    function: F,
    len: usize,
    outside: OutsideJumps<'a>,
}

impl<'a, F: Function> Target<'a, F> {
    /// The function, the length in bytes of its code from the entry, as a symbol table or unwind
    /// information gives it, and what a search for jumps from outside found.
    ///
    /// The length alone is not enough: it leaves out separate cold parts of the function and code
    /// that enters it in the middle. The engine reads `len` bytes to find direct branches into the
    /// replaced bytes, and takes the rest from `outside`.
    pub const fn new(function: F, len: usize, outside: OutsideJumps<'a>) -> Self {
        Self {
            function,
            len,
            outside,
        }
    }

    pub fn function(self) -> F {
        self.function
    }
}

/// An installed hook. Dropping it leaves the hook installed for the rest of the process.
#[derive(Debug)]
pub struct Hook<F: Function> {
    installed: Box<engine::Installed>,
    original: F::Original,
}

/// A refused removal: the hook is handed back unchanged and stays installed.
pub struct Refusal<F: Function> {
    pub hook: Hook<F>,
    pub error: HookError,
}

impl<F: Function> fmt::Debug for Refusal<F> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Refusal")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl<F: Function> Hook<F> {
    /// Redirects `target` to `detour`.
    ///
    /// # Errors
    ///
    /// A [`HookError`] when the entry cannot be hooked safely or a system call fails. The bytes of
    /// the target are then as they were, and so is the rest, with two exceptions, both after a
    /// second failed system call: with [`HookError::ProtectionLost`] the target's page is no longer
    /// executable, and with a [`HookError::System`] that names `munmap` an unused trampoline page
    /// stays mapped.
    ///
    /// # Safety
    ///
    /// - `target` covers the readable machine code of one function from its entry, which follows the
    ///   C calling convention of `F`. For a target with Rust's own ABI this was proven for its real
    ///   signature on the pinned build (see [`Function`]);
    /// - no code outside the function and no computed jump inside it leads into its first bytes
    ///   unless [`OutsideJumps`] names it;
    /// - no unwind reaches the end of `detour`: it calls the original through [`abort_on_unwind`],
    ///   which aborts the process when the original unwinds (see "Unwinding" in the
    ///   [crate documentation](crate#unwinding));
    /// - the target and the detour stay mapped for as long as the hook is installed, and the target
    ///   until [`Hook::remove`] returns: do not unload their libraries;
    /// - during the call no other thread and no signal handler runs the target or, on macOS, any
    ///   code in the pages of the target's first 16 bytes (install at start);
    /// - those pages hold none of the code this crate and the system functions it calls run;
    /// - on macOS the calling thread is not in JIT write mode
    ///   (`pthread_jit_write_protect_np(0)`): the call leaves it in the normal, protected mode, and
    ///   the system offers no way to read the mode and put it back;
    /// - `detour` has the signature and calling convention of `F`.
    pub unsafe fn install(target: Target<'_, F>, detour: F) -> Result<Self, HookError> {
        let request = engine::Request {
            target: target.function.address() as u64,
            len: target.len,
            detour: detour.address() as u64,
            outside: target.outside.targets,
        };
        // SAFETY: forwarded from this function's contract.
        let installed = unsafe { engine::install(&mut sys::Native, request) }?;
        // SAFETY: the trampoline runs the target's original code, which has the signature of `F`.
        let original = unsafe { F::original_at(installed.trampoline() as usize) };
        Ok(Self {
            installed: Box::new(installed),
            original,
        })
    }

    /// The function as it was before the hook, callable from the detour and from anywhere else
    /// until [`Hook::remove`]. A detour calls it through [`abort_on_unwind`]: no unwind of the
    /// original may reach the end of the detour (see "Unwinding" in the
    /// [crate documentation](crate#unwinding)).
    pub fn original(&self) -> F::Original {
        self.original
    }

    /// Puts the original bytes back and releases the trampoline.
    ///
    /// # Errors
    ///
    /// Hands the hook back, still installed, with [`HookError::Overwritten`] when the patched
    /// bytes are no longer the hook's own, or with the error of a failed system call. After a second
    /// failed system call the target may already run unhooked, or on macOS its page may not be
    /// executable ([`HookError::ProtectionLost`]).
    ///
    /// # Safety
    ///
    /// - no thread runs the target's first instructions or the trampoline during the call;
    /// - no thread is still inside the trampoline (a detour that has called the original and not
    ///   yet returned), and none calls [`Hook::original`]'s function afterwards: its page is
    ///   unmapped, so such a thread would fault;
    /// - the target is still mapped;
    /// - what [`Hook::install`] requires of threads, signal handlers, the target's pages and the JIT
    ///   write mode holds for this call too.
    pub unsafe fn remove(self) -> Result<(), Refusal<F>> {
        // SAFETY: forwarded from this function's contract.
        match unsafe { engine::remove(&mut sys::Native, &self.installed) } {
            Ok(()) => Ok(()),
            Err(error) => Err(Refusal { hook: self, error }),
        }
    }
}
