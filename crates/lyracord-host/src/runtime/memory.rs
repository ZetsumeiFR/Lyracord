use std::alloc::Layout;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;
use std::sync::OnceLock;

use thiserror::Error;

use crate::{Located, Refusal};

/// Size and alignment. Null when there is no memory. The client counts what it gives.
type Allocate = unsafe extern "C" fn(usize, usize) -> *mut u8;
/// The address, and the size and alignment it was asked for with.
type Release = unsafe extern "C" fn(*mut u8, usize, usize);

#[derive(Clone, Copy, Debug)]
pub(super) struct Allocator {
    pub allocate: Allocate,
    pub release: Release,
}

static ALLOCATOR: OnceLock<Allocator> = OnceLock::new();

/// # Safety
/// As for [`super::install`].
pub(super) unsafe fn install(located: &Located) -> Result<(), Refusal> {
    let address = |name| located.address(name).ok_or(Refusal::NoFunction(name));
    // SAFETY: the signatures were proven on the pinned builds.
    let allocator = unsafe {
        Allocator {
            allocate: std::mem::transmute::<usize, Allocate>(address("allocate")?),
            release: std::mem::transmute::<usize, Release>(address("release")?),
        }
    };
    take_into_use(allocator)
}

pub(super) fn take_into_use(allocator: Allocator) -> Result<(), Refusal> {
    if !allocator.keeps_its_word() {
        return Err(Refusal::Unproven("the client's allocator"));
    }
    ALLOCATOR.set(allocator).map_err(|_| Refusal::Twice)
}

impl Allocator {
    /// Tries it out: the order of the arguments, and that the memory is the system's.
    fn keeps_its_word(self) -> bool {
        [(4096, 64), (24, 8), (40, 1)].iter().all(|&(size, align)| {
            // SAFETY: a valid size and alignment; the memory goes back with the same.
            unsafe {
                let start = (self.allocate)(size, align);
                if start.is_null() {
                    return false;
                }
                let is_right = start.addr().is_multiple_of(align)
                    && (size..size + 4096).contains(&size_of_allocation(start));
                if is_right {
                    // Only now: another order of the arguments gives a smaller block.
                    start.write_bytes(0xa5, size);
                }
                (self.release)(start, size, align);
                is_right
            }
        })
    }
}

/// How much the system gave for an address.
///
/// # Safety
/// The address is one of the system's allocator.
unsafe fn size_of_allocation(start: *const u8) -> usize {
    // SAFETY: passed on.
    #[cfg(target_os = "linux")]
    unsafe {
        libc::malloc_usable_size(start.cast_mut().cast())
    }
    // SAFETY: passed on.
    #[cfg(target_os = "macos")]
    unsafe {
        libc::malloc_size(start.cast())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum NoMemory {
    #[error("the client's allocator was not found")]
    Missing,
    /// The client never asks for memory without a size either; its empty texts and lists have none.
    #[error("a block needs a size")]
    Empty,
    #[error("the client has no memory left")]
    Refused,
}

/// Memory of the client's allocator that Lyracord owns. Dropping it gives it back.
///
/// The client owns it after [`give`](Self::give), and frees it when it is done. What the client gives away
/// becomes a block with [`take`](Self::take).
///
/// Memory of the web views, `libcef.so`, never meets a block: that library has an allocator of its own. An address does
/// not show whose it is, so go by who handed it over; `docs/sites/shared.md` has the rule.
#[derive(Debug)]
pub struct Block {
    start: NonNull<u8>,
    layout: Layout,
    release: Release,
}

// SAFETY: it owns its bytes, and the client's allocator serves every thread.
unsafe impl Send for Block {}
// SAFETY: shared, it can only be read.
unsafe impl Sync for Block {}

impl Block {
    /// A block filled with zeros.
    ///
    /// # Errors
    /// [`NoMemory`]
    pub fn zeroed(layout: Layout) -> Result<Self, NoMemory> {
        let allocator = ALLOCATOR.get().ok_or(NoMemory::Missing)?;
        if layout.size() == 0 {
            return Err(NoMemory::Empty);
        }
        // SAFETY: the size is not zero, and a layout is always valid.
        let start = unsafe { (allocator.allocate)(layout.size(), layout.align()) };
        let start = NonNull::new(start).ok_or(NoMemory::Refused)?;
        // SAFETY: the memory is new and of this size.
        unsafe { start.write_bytes(0, layout.size()) };
        Ok(Self {
            start,
            layout,
            release: allocator.release,
        })
    }

    /// A copy of these bytes, such as the content of a text or of a `Vec<u8>` whose capacity is its length.
    ///
    /// # Errors
    /// [`NoMemory`]
    pub fn copy_of(bytes: &[u8]) -> Result<Self, NoMemory> {
        let layout = Layout::for_value(bytes);
        let mut block = Self::zeroed(layout)?;
        block.bytes_mut().copy_from_slice(bytes);
        Ok(block)
    }

    /// Takes over memory that the client owned.
    ///
    /// # Errors
    /// [`NoMemory::Missing`] and [`NoMemory::Empty`]; the memory still belongs to whoever had it.
    ///
    /// # Safety
    /// The client's allocator gave it with exactly this layout, all its bytes are written, and neither the client nor
    /// anybody else uses or frees it afterwards.
    pub unsafe fn take(start: NonNull<u8>, layout: Layout) -> Result<Self, NoMemory> {
        let allocator = ALLOCATOR.get().ok_or(NoMemory::Missing)?;
        if layout.size() == 0 {
            return Err(NoMemory::Empty);
        }
        Ok(Self {
            start,
            layout,
            release: allocator.release,
        })
    }

    /// Hands the memory to the client, which has to free it with this block's layout. Until somebody
    /// does, it is in use.
    pub fn give(self) -> NonNull<u8> {
        ManuallyDrop::new(self).start
    }

    pub fn layout(&self) -> Layout {
        self.layout
    }

    pub fn bytes(&self) -> &[u8] {
        // SAFETY: the block owns these bytes, and all of them are written.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.layout.size()) }
    }

    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, and nobody else has them.
        unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr(), self.layout.size()) }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: the client's allocator gave the memory with this layout, and nobody uses it any more.
        unsafe { (self.release)(self.start.as_ptr(), self.layout.size(), self.layout.align()) };
    }
}
