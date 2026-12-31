//! Reads the program file or the running program, and finds what its code refers to.
//!
//! [`Image`] answers what needs no index: bytes, pointers, function bounds, calls from one
//! function. [`Index`] reads all the code once and answers who refers to an address. Every query
//! returns all candidates in address order; choosing one is up to the caller.
//!
//! Supported are position-independent ELF for x86_64 and thin Mach-O for arm64.

#![allow(unsafe_code)]

#[cfg(test)]
extern crate self as lyracord_image;

mod bytes;
mod calls;
mod code;
mod elf;
mod error;
mod image;
mod index;
mod layout;
mod live;
mod macho;
mod panics;
mod pointers;

pub use calls::Call;
pub use code::ReferenceKind;
pub use error::Error;
pub use image::{Architecture, Function, Image, PointerCoverage};
pub use index::{Index, Reference};
pub use layout::{Address, FileOffset, MemoryAddress};
pub use panics::{PanicLocation, PanicReference};
