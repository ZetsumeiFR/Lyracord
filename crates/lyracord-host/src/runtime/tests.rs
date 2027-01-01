//! The access on a client as small as it can be: an allocator that counts, and a loop that runs tasks.

use std::alloc::{GlobalAlloc, Layout, System};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::memory::{Allocator, take_into_use};
use super::{Block, Frame, NoMemory, request_frame};
use crate::Refusal;

#[cfg(target_os = "linux")]
mod interface;

static IN_USE: AtomicUsize = AtomicUsize::new(0);

unsafe extern "C" fn allocate(size: usize, align: usize) -> *mut u8 {
    // More than any test asks for: a client without memory.
    if size > 1 << 30 {
        return std::ptr::null_mut();
    }
    // As the system does: macOS notices swapped arguments only by an alignment that there cannot be, because it gives a
    // whole page for 64 bytes with an alignment of 4096.
    let Ok(layout) = Layout::from_size_align(size, align) else {
        return std::ptr::null_mut();
    };
    IN_USE.fetch_add(size, Ordering::Relaxed);
    // SAFETY: as the caller says.
    unsafe { System.alloc(layout) }
}

unsafe extern "C" fn release(start: *mut u8, size: usize, align: usize) {
    IN_USE.fetch_sub(size, Ordering::Relaxed);
    // SAFETY: as the caller says.
    unsafe { System.dealloc(start, Layout::from_size_align(size, align).unwrap()) }
}

unsafe extern "C" fn allocate_swapped(align: usize, size: usize) -> *mut u8 {
    // SAFETY: as the caller says.
    unsafe { allocate(size, align) }
}

unsafe extern "C" fn no_memory(_: usize, _: usize) -> *mut u8 {
    std::ptr::null_mut()
}

#[test]
fn memory_goes_both_ways_and_nothing_is_lost() {
    let layout = Layout::from_size_align(100, 32).unwrap();
    assert_eq!(Block::zeroed(layout).err(), Some(NoMemory::Missing));
    let wrong = [allocate_swapped, no_memory].map(|allocate| Allocator { allocate, release });
    for wrong in wrong {
        let refused = take_into_use(wrong);
        assert!(matches!(refused, Err(Refusal::Unproven(_))), "{refused:?}");
    }
    take_into_use(Allocator { allocate, release }).unwrap();
    let before = IN_USE.load(Ordering::Relaxed);

    let mut block = Block::zeroed(layout).unwrap();
    assert_eq!(block.bytes(), [0; 100]);
    assert!(block.bytes().as_ptr().addr().is_multiple_of(32));
    block.bytes_mut()[99] = 7;
    assert_eq!(IN_USE.load(Ordering::Relaxed), before + 100);

    // The client frees what it was given.
    let start = block.give();
    assert_eq!(IN_USE.load(Ordering::Relaxed), before + 100);
    // SAFETY: given one line above.
    unsafe { release(start.as_ptr(), 100, 32) };
    assert_eq!(IN_USE.load(Ordering::Relaxed), before);

    // Lyracord frees what it took, on any thread.
    // SAFETY: a new block whose bytes are all written.
    let block = unsafe {
        let start = NonNull::new(allocate(5, 1)).unwrap();
        start.copy_from_nonoverlapping(NonNull::from(b"hello").cast(), 5);
        Block::take(start, Layout::new::<[u8; 5]>()).unwrap()
    };
    std::thread::spawn(move || assert_eq!(block.bytes(), b"hello"))
        .join()
        .unwrap();
    assert_eq!(IN_USE.load(Ordering::Relaxed), before);

    assert_eq!(Block::copy_of(b"").err(), Some(NoMemory::Empty));
    let huge = Layout::from_size_align(2 << 30, 8).unwrap();
    assert_eq!(Block::zeroed(huge).err(), Some(NoMemory::Refused));
    assert_eq!(Block::copy_of(b"text").unwrap().bytes(), b"text");
    assert_eq!(IN_USE.load(Ordering::Relaxed), before);
}

/// Without the anchor nothing is hooked, and the caller learns that it has to wait.
#[test]
fn without_a_way_to_ask_the_next_frame_counts() {
    assert_eq!(request_frame(), Frame::Next);
}
