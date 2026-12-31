//! Where the parts of an image are, and the one place that converts between addresses in the
//! file, in the image and in memory.

use std::fmt;
use std::ops::Range;

use crate::error::{Error, Result};

macro_rules! position {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub u64);

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({:#x})"), self.0)
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{:#x}", self.0)
            }
        }
    };
}

position! {
    /// An address as the linker assigned it. It is the same in the file and in every process, and
    /// it is what `objdump` and `nm` print.
    Address
}
position! {
    /// A position in the file.
    FileOffset
}
position! {
    /// An address in the running process, which differs at every start.
    MemoryAddress
}

/// Processes use 47 bits for addresses. On arm64, tags and pointer signatures are above them.
const ADDRESS_BITS: u64 = 0x7fff_ffff_ffff;

/// A loaded part of an image, as its header describes it.
#[derive(Clone, Debug)]
pub(crate) struct SegmentPlan {
    pub(crate) address: u64,
    pub(crate) memory_size: u64,
    pub(crate) file_offset: u64,
    pub(crate) file_size: u64,
    pub(crate) executable: bool,
}

pub(crate) enum Content {
    File(Range<usize>),
    /// Read-only memory of this process.
    Memory(&'static [u8]),
    /// Memory that can change, copied once.
    Copied(Box<[u8]>),
}

struct Segment {
    plan: SegmentPlan,
    content: Content,
}

enum Source {
    File(Vec<u8>),
    /// The running process, with the distance from image addresses to memory addresses.
    Process {
        bias: u64,
    },
}

pub(crate) struct Layout {
    base: u64,
    end: u64,
    segments: Vec<Segment>,
    source: Source,
}

impl Layout {
    pub(crate) fn from_file(file: Vec<u8>, plans: Vec<SegmentPlan>) -> Result<Self> {
        let length = file.len();
        // Segments that share file content would let a small file ask for endless work.
        let total = plans
            .iter()
            .try_fold(0_u64, |sum, plan| sum.checked_add(plan.file_size));
        let contents = plans
            .iter()
            .map(|plan| {
                let start = usize::try_from(plan.file_offset).ok()?;
                let end = start.checked_add(usize::try_from(plan.file_size).ok()?)?;
                (end <= length).then_some(Content::File(start..end))
            })
            .collect::<Option<Vec<_>>>()
            .ok_or(Error::Truncated("a segment"))?;
        if total.is_none_or(|total| total > length as u64) {
            return Err(Error::Malformed("segments that overlap in the file"));
        }
        Self::new(plans, contents, Source::File(file))
    }

    pub(crate) fn from_process(
        plans: Vec<SegmentPlan>,
        contents: Vec<Content>,
        bias: u64,
    ) -> Result<Self> {
        Self::new(plans, contents, Source::Process { bias })
    }

    fn new(plans: Vec<SegmentPlan>, contents: Vec<Content>, source: Source) -> Result<Self> {
        let mut segments: Vec<_> = plans
            .into_iter()
            .zip(contents)
            .map(|(plan, content)| Segment { plan, content })
            .collect();
        segments.sort_by_key(|segment| segment.plan.address);
        let base = segments
            .first()
            .ok_or(Error::Malformed("image without segments"))?
            .plan
            .address;
        let mut end = base;
        for Segment { plan, .. } in &segments {
            if plan.address < end || plan.file_size > plan.memory_size {
                return Err(Error::Malformed("segment table"));
            }
            end = plan
                .address
                .checked_add(plan.memory_size)
                .ok_or(Error::Malformed("segment table"))?;
        }
        // No process has such addresses, and arithmetic on them could overflow.
        if end > ADDRESS_BITS {
            return Err(Error::Malformed("segment addresses"));
        }
        // Everything inside is stored as a 32-bit distance from the base.
        if end - base > u64::from(u32::MAX) {
            return Err(Error::Unsupported("an image over 4 GiB"));
        }
        Ok(Self {
            base,
            end,
            segments,
            source,
        })
    }

    /// The addresses from the first segment to the last.
    pub(crate) fn range(&self) -> Range<u64> {
        self.base..self.end
    }

    pub(crate) fn is_process(&self) -> bool {
        matches!(self.source, Source::Process { .. })
    }

    pub(crate) fn relative(&self, address: u64) -> Option<u32> {
        if !self.range().contains(&address) {
            return None;
        }
        u32::try_from(address - self.base).ok()
    }

    pub(crate) fn absolute(&self, relative: u32) -> Address {
        Address(self.base + u64::from(relative))
    }

    fn segment(&self, address: u64) -> Option<&Segment> {
        let after = self
            .segments
            .partition_point(|segment| segment.plan.address <= address);
        let segment = &self.segments[after.checked_sub(1)?];
        (address - segment.plan.address < segment.plan.memory_size).then_some(segment)
    }

    pub(crate) fn is_loaded(&self, address: u64) -> bool {
        self.segment(address).is_some()
    }

    fn content<'layout>(&'layout self, segment: &'layout Segment) -> &'layout [u8] {
        match (&segment.content, &self.source) {
            (Content::File(range), Source::File(file)) => &file[range.clone()],
            (Content::Memory(bytes), _) => bytes,
            (Content::Copied(bytes), _) => bytes,
            (Content::File(_), Source::Process { .. }) => &[],
        }
    }

    /// The stored bytes from an address to the end of its segment.
    pub(crate) fn bytes_from(&self, address: u64) -> Option<&[u8]> {
        let segment = self.segment(address)?;
        self.content(segment)
            .get(usize::try_from(address - segment.plan.address).ok()?..)
    }

    pub(crate) fn bytes(&self, address: u64, length: usize) -> Option<&[u8]> {
        self.bytes_from(address)?.get(..length)
    }

    /// The stored bytes of each segment, with the address of the first one.
    pub(crate) fn contents(&self) -> impl Iterator<Item = (&SegmentPlan, &[u8])> {
        self.segments
            .iter()
            .map(|segment| (&segment.plan, self.content(segment)))
    }

    pub(crate) fn file_offset(&self, address: Address) -> Option<FileOffset> {
        let plan = &self.segment(address.0)?.plan;
        let distance = address.0 - plan.address;
        (distance < plan.file_size).then_some(FileOffset(plan.file_offset + distance))
    }

    pub(crate) fn address_of_offset(&self, offset: FileOffset) -> Option<Address> {
        self.segments.iter().find_map(|Segment { plan, .. }| {
            let distance = offset.0.checked_sub(plan.file_offset)?;
            (distance < plan.file_size).then_some(Address(plan.address + distance))
        })
    }

    pub(crate) fn memory_address(&self, address: Address) -> Option<MemoryAddress> {
        match self.source {
            Source::Process { bias } if self.is_loaded(address.0) => {
                Some(MemoryAddress(address.0.wrapping_add(bias)))
            }
            Source::Process { .. } | Source::File(_) => None,
        }
    }

    /// The image address behind a pointer in memory, without its tag or signature.
    pub(crate) fn address_of_memory(&self, memory: MemoryAddress) -> Option<Address> {
        match self.source {
            Source::Process { bias } => {
                let address = (memory.0 & ADDRESS_BITS).wrapping_sub(bias);
                self.is_loaded(address).then_some(Address(address))
            }
            Source::File(_) => None,
        }
    }
}

/// The range that holds an address, among sorted ones.
pub(crate) fn range_at(ranges: &[Range<u64>], address: u64) -> Option<&Range<u64>> {
    let after = ranges.partition_point(|range| range.start <= address);
    ranges[..after]
        .last()
        .filter(|range| range.contains(&address))
}

/// The address part of a pointer stored in a file, without its tag or signature.
pub(crate) fn without_tag(pointer: u64) -> u64 {
    pointer & ADDRESS_BITS
}

#[cfg(test)]
mod tests {
    use super::{Error, Layout, SegmentPlan};

    fn layout(segments: &[(u64, u64, u64)]) -> Result<Layout, Error> {
        let plans = segments
            .iter()
            .map(|&(address, memory_size, file_size)| SegmentPlan {
                address,
                memory_size,
                file_offset: 0,
                file_size,
                executable: true,
            });
        Layout::from_file(vec![0; 64], plans.collect())
    }

    #[test]
    fn refuses_segments_no_program_can_have() {
        assert!(layout(&[(0x1000, 0x1000, 64)]).is_ok());
        let malformed = |segments: &[_]| matches!(layout(segments), Err(Error::Malformed(_)));
        assert!(malformed(&[]));
        assert!(
            malformed(&[(u64::MAX - 0x1000, 0x1000, 64)]),
            "above every process"
        );
        assert!(
            malformed(&[(u64::MAX, 0x1000, 64)]),
            "past the last address"
        );
        assert!(
            malformed(&[(0x1000, 0x1000, 0), (0x1800, 0x1000, 0)]),
            "overlap in memory"
        );
        assert!(
            malformed(&[(0x1000, 0x1000, 64), (0x2000, 0x1000, 64)]),
            "overlap in the file"
        );
        assert!(malformed(&[(0x1000, 32, 64)]), "more stored than loaded");
        assert!(matches!(
            layout(&[(0x1000, 0x1000, 65)]),
            Err(Error::Truncated(_))
        ));
        let wide = [(0, 0x1000, 0), (0x1_0000_0000, 0x1000, 0)];
        assert!(matches!(layout(&wide), Err(Error::Unsupported(_))));
    }
}
