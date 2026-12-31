//! Panic locations: the source file, line and column that Rust stores for each place that can
//! panic, and that the code passes to the panic function.

use crate::bytes::{u32_at, u64_at};
use crate::image::Image;
use crate::index::{Index, Reference};
use crate::layout::Address;

/// A `core::panic::Location` stored in the image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PanicLocation {
    pub address: Address,
    pub line: u32,
    pub column: u32,
}

/// Code that refers to a panic location.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PanicReference {
    pub location: PanicLocation,
    pub reference: Reference,
}

impl Image {
    /// The panic locations in a source file, named as the compiler was given it, at a column.
    pub fn panic_locations(&self, file: &str, column: u32) -> Vec<PanicLocation> {
        let mut found: Vec<_> = self
            .find(file)
            .into_iter()
            .flat_map(|text| self.pointer_slots(text))
            .filter_map(|address| {
                // The pointer is followed by the length of the name, the line and the column.
                let rest = self.bytes(Address(address.0 + 8), 16)?;
                let location = PanicLocation {
                    address,
                    line: u32_at(rest, 8)?,
                    column: u32_at(rest, 12)?,
                };
                (u64_at(rest, 0)? == file.len() as u64 && location.column == column)
                    .then_some(location)
            })
            .collect();
        found.sort_unstable();
        found
    }
}

impl Index<'_> {
    /// All code that refers to a panic location with this source file and column.
    pub fn panic_references(&self, file: &str, column: u32) -> Vec<PanicReference> {
        self.image()
            .panic_locations(file, column)
            .into_iter()
            .flat_map(|location| {
                self.references_to(location.address)
                    .into_iter()
                    .map(move |reference| PanicReference {
                        location,
                        reference,
                    })
            })
            .collect()
    }
}
