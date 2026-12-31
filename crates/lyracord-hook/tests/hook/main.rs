//! Integration tests of the public hook interface on functions owned by the tests.
#![allow(unsafe_code)]

#[path = "../fixtures/mod.rs"]
mod fixtures;

mod abi;
mod child;
mod cycles;
mod forms;
mod inject;
mod mappings;
mod native;
mod outside;
mod protection;
mod refusals;
#[cfg(target_os = "macos")]
mod system;
mod unwind;

use lyracord_hook::{Function, OutsideJumps, Target, abort_on_unwind};

/// A test function that other code enters only by calling it.
fn target<F: Function>(function: F, len: usize) -> Target<'static, F> {
    // SAFETY: the fixtures passed here have no parts outside their length and no code jumps into them.
    Target::new(function, len, unsafe { OutsideJumps::searched(&[]) })
}
