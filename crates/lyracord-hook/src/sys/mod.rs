//! The system calls the engine makes, behind one trait so that tests can fail any one of them.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "linux")]
pub(crate) use linux::Native;
#[cfg(target_os = "macos")]
pub(crate) use macos::{Access, Native};

/// A failed system call and its error code (`errno` or `kern_return_t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SysError {
    pub call: &'static str,
    pub code: i32,
}

impl From<SysError> for crate::HookError {
    fn from(error: SysError) -> Self {
        Self::System {
            call: error.call,
            code: error.code,
        }
    }
}

/// Memory protection as read, write and execute bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Prot(pub u8);

impl Prot {
    pub(crate) const READ: u8 = 1;
    pub(crate) const WRITE: u8 = 2;
    pub(crate) const EXECUTE: u8 = 4;
}

/// A mapped range of the address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Region {
    pub start: u64,
    pub end: u64,
    pub prot: Prot,
}

/// The system calls of the engine. The `unsafe` methods write or unmap memory.
pub(crate) trait System {
    fn page_size(&self) -> u64;

    /// Every mapped range of this process, in address order. macOS describes all system libraries
    /// as a few large read-only blocks: right for finding free places, since nothing can be mapped
    /// inside them, and wrong for the protection of a page in them.
    fn regions(&mut self) -> Result<Vec<Region>, SysError>;

    /// Maps `len` bytes of fresh memory for a trampoline exactly at `at`. `Ok(false)` when the
    /// place is taken or unusable.
    fn map_at(&mut self, at: u64, len: u64) -> Result<bool, SysError>;

    /// # Safety
    ///
    /// `[at, at + len)` was mapped by [`System::map_at`] and no thread runs code in it.
    unsafe fn unmap(&mut self, at: u64, len: u64) -> Result<(), SysError>;

    /// Copies `bytes` to the start of a page from [`System::map_at`], then makes its `len` bytes
    /// executable. The page is never writable and executable for the calling thread at once.
    ///
    /// # Safety
    ///
    /// As for [`System::unmap`].
    unsafe fn fill_code(&mut self, at: u64, len: u64, bytes: &[u8]) -> Result<(), SysError>;

    /// Writes `bytes` over code at `at` through `/proc/self/mem`: the page's protection never
    /// changes and no part of it stops being executable.
    ///
    /// # Safety
    ///
    /// `[at, at + bytes.len())` is mapped code that no thread runs during the call.
    #[cfg(target_os = "linux")]
    unsafe fn overwrite(&mut self, at: u64, bytes: &[u8]) -> Result<(), SysError>;

    /// The protection of the page that holds `address`, or `None` when nothing is mapped there.
    #[cfg(target_os = "macos")]
    fn protection(&mut self, address: u64) -> Result<Option<Prot>, SysError>;

    /// Changes the protection of whole pages.
    ///
    /// # Safety
    ///
    /// While a page is writable it is not executable: no thread may run code in it, including
    /// the code of this crate and the system functions it calls.
    #[cfg(target_os = "macos")]
    unsafe fn protect(&mut self, at: u64, len: u64, access: Access) -> Result<(), SysError>;

    /// Copies `bytes` to `at` and invalidates the instruction cache there.
    ///
    /// # Safety
    ///
    /// `[at, at + bytes.len())` is writable and no thread runs code in it.
    #[cfg(target_os = "macos")]
    unsafe fn store(&mut self, at: u64, bytes: &[u8]);
}

/// Copies `len` bytes of code starting at `at`.
///
/// # Safety
///
/// `[at, at + len)` is mapped and readable.
pub(crate) unsafe fn read(at: u64, len: usize) -> Vec<u8> {
    // SAFETY: the caller guarantees the range is mapped and readable; code is plain bytes.
    unsafe { std::slice::from_raw_parts(at as *const u8, len) }.to_vec()
}

/// The `errno` of the last failed call on this thread.
fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}
