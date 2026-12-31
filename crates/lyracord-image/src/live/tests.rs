//! These run inside the unit-test program, which on macOS has the older form of fixups.

use std::hint::black_box;

use super::{Region, writable};
use crate::{Address, Image, MemoryAddress};
use variables::constant_pointers;

#[path = "../../tests/live/variables.rs"]
mod variables;

static TEXT: [u8; 16] = *b"packed target at";

/// A pointer four bytes after an aligned address. Apple's linker accepts it only in this form.
#[repr(C, packed(4))]
struct Packed(u32, &'static [u8; 16]);
#[repr(align(8))]
struct Aligned(Packed);
static PACKED: Aligned = Aligned(Packed(1, &TEXT));

#[test]
fn a_range_must_be_mapped_and_readable_as_a_whole() {
    let region = |range, readable, writable| Region {
        range,
        readable,
        writable,
    };
    let regions = [
        region(0x1000..0x2000, true, false),
        region(0x2000..0x3000, true, true),
        region(0x4000..0x5000, true, false),
        region(0x5000..0x6000, false, false),
    ];
    assert!(matches!(writable(&regions, 0x1000..0x2000), Ok(false)));
    assert!(matches!(writable(&regions, 0x1800..0x2800), Ok(true)));
    assert!(writable(&regions, 0x2800..0x4800).is_err(), "a hole");
    assert!(writable(&regions, 0x4800..0x5800).is_err(), "not readable");
    assert!(writable(&regions, 0x5800..0x6800).is_err());
    assert!(writable(&regions, 0x0..0x1800).is_err());
}

#[test]
fn a_packed_pointer_is_the_same_in_memory_and_in_the_file() {
    let file = Image::open(std::env::current_exe().unwrap()).unwrap();
    // SAFETY: nothing changes this program's code or constants while the test runs.
    let live = unsafe { Image::current_process() }.unwrap();
    let at = |pointer: *const u8| {
        live.address_of_memory(MemoryAddress(pointer as u64))
            .unwrap()
    };
    let packed = black_box(&PACKED);
    assert_eq!((packed.0.0, { packed.0.1 }), (1, &TEXT));
    let (slot, text) = (
        Address(at((&raw const *packed).cast()).0 + 4),
        at(TEXT.as_ptr()),
    );
    for (image, name) in [(&file, "file"), (&live, "memory")] {
        assert_eq!(image.pointer_at(slot), Some(text), "{name}");
        assert_eq!(image.pointer_slots(text), [slot], "{name}");
        assert!(
            image.pointers().any(|found| found == (slot, text)),
            "{name}"
        );
    }
    assert_eq!(constant_pointers(&file), constant_pointers(&live));
}
