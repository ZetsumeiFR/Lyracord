//! The main program of this process. Its memory is only ever read, and only after the system
//! has said that it is mapped and readable.

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
#[path = "live/linux.rs"]
mod system;
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[path = "live/macos.rs"]
mod system;
#[cfg(not(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
)))]
#[path = "live/unsupported.rs"]
mod system;

use std::ops::Range;

use crate::error::{Error, Result};
use crate::layout::{Content, SegmentPlan};
use crate::{elf, macho};

pub(crate) use system::main_program;

#[cfg_attr(
    target_os = "macos",
    expect(dead_code, reason = "each system has one format")
)]
#[cfg_attr(
    target_os = "linux",
    expect(dead_code, reason = "each system has one format")
)]
pub(crate) enum Headers {
    Elf(elf::Headers),
    /// And its data as the file holds it, when the file is still the one that was started.
    Macho(macho::Headers, Option<macho::StoredData>),
}

/// Mapped memory of this process.
struct Region {
    range: Range<u64>,
    readable: bool,
    writable: bool,
}

pub(crate) struct Program {
    pub(crate) headers: Headers,
    /// The distance from image addresses to memory addresses.
    pub(crate) bias: u64,
    regions: Vec<Region>,
}

impl Program {
    /// The content of each segment, in the order of the headers.
    pub(crate) fn contents(&self) -> Result<Vec<Content>> {
        let segments = match &self.headers {
            Headers::Elf(headers) => &headers.segments,
            Headers::Macho(headers, _) => &headers.segments,
        };
        segments.iter().map(|plan| self.content(plan)).collect()
    }

    fn content(&self, plan: &SegmentPlan) -> Result<Content> {
        let start = plan.address.wrapping_add(self.bias);
        let end = start
            .checked_add(plan.file_size)
            .ok_or(Error::Malformed("segment table"))?;
        let length =
            usize::try_from(plan.file_size).map_err(|_| Error::Malformed("segment table"))?;
        if length == 0 {
            return Ok(Content::Copied(Box::default()));
        }
        if writable(&self.regions, start..end)? {
            return system::copy(start, length).map(Content::Copied);
        }
        // SAFETY: the system listed the whole range as mapped, readable and not writable, which
        // also makes it shorter than the address space. That it stays so until the image is
        // dropped is what the caller of `Image::current_process` promises.
        Ok(Content::Memory(unsafe {
            std::slice::from_raw_parts(start as *const u8, length)
        }))
    }
}

/// Whether any part of the range can be written; an error when a part cannot be read.
fn writable(regions: &[Region], range: Range<u64>) -> Result<bool> {
    let mut position = range.start;
    let mut writable = false;
    for region in regions {
        if position >= range.end {
            break;
        }
        if region.range.contains(&position) {
            if !region.readable {
                return Err(Error::Process("a part of it is not readable"));
            }
            writable |= region.writable;
            position = region.range.end;
        }
    }
    if position < range.end {
        return Err(Error::Process("a part of it is not mapped"));
    }
    Ok(writable)
}

#[cfg(test)]
mod tests;
