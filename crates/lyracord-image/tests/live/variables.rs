//! Which parts of this program can have changed since it was started.

use std::ops::Range;

use lyracord_image::{Address, Image};
use object::{Object, ObjectSection};

/// All pointers in constant data. Variables are left out: the standard library has changed some
/// of them by now.
pub fn constant_pointers(image: &Image) -> Vec<(Address, Address)> {
    let variables = variables();
    image
        .pointers()
        .filter(|(slot, _)| !variables.iter().any(|range| range.contains(&slot.0)))
        .collect()
}

fn variables() -> Vec<Range<u64>> {
    let bytes = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    let object = object::File::parse(&*bytes).unwrap();
    let variables: Vec<_> = object
        .sections()
        .filter(|section| matches!(section.name(), Ok(".data" | "__data" | "__thread_vars")))
        .map(|section| section.address()..section.address() + section.size())
        .collect();
    assert!(!variables.is_empty());
    variables
}
