//! Mach-O for arm64. The loader maps all of it, the tables for the loader included, so a file and
//! a process are read the same way.

mod chained;
mod rebase;

use std::ops::Range;

use object::LittleEndian;
use object::macho::{self, MachHeader64};
use object::read::macho::{LoadCommandVariant, MachHeader as _, Section as _};

use crate::bytes::{Cursor, u64_at};
use crate::error::{Error, Result};
use crate::image::{Function, PointerCoverage, Tables};
use crate::layout::{Address, FileOffset, Layout, SegmentPlan};
use crate::pointers::{Collector, Pointers};

/// Position and size in the file.
type Part = (u32, u32);

/// Data segments as the file holds them: address and content.
pub(crate) type StoredData = Vec<(u64, Vec<u8>)>;

/// The parts of a Mach-O file that its load commands name.
pub(crate) struct Headers {
    pub(crate) segments: Vec<SegmentPlan>,
    /// The addresses of all segments, those without content included: rebasing counts them.
    segment_addresses: Vec<u64>,
    /// Where the file starts in the image; most tables count from here.
    pub(crate) header_address: u64,
    linkedit_address: u64,
    pub(crate) build_id: Option<[u8; 16]>,
    code: Vec<Range<u64>>,
    /// Slots for imported functions. Files with the older fixups store the address of a helper
    /// there, which the loader replaces.
    lazy_slots: Vec<Range<u64>>,
    function_starts: Option<Part>,
    pub(crate) chained_fixups: Option<Part>,
    rebase: Option<Part>,
}

impl Headers {
    pub(crate) fn parse(data: &[u8]) -> Result<Self> {
        const COMMANDS: Error = Error::Malformed("load commands");
        let endian = LittleEndian;
        let header = MachHeader64::<LittleEndian>::parse(data, 0)
            .map_err(|_| Error::Truncated("the Mach-O header"))?;
        if header.cputype(endian) != macho::CPU_TYPE_ARM64 {
            return Err(Error::Unsupported(
                "a Mach-O file for another processor than arm64",
            ));
        }
        let mut found = Self {
            segments: Vec::new(),
            segment_addresses: Vec::new(),
            header_address: 0,
            linkedit_address: 0,
            build_id: None,
            code: Vec::new(),
            lazy_slots: Vec::new(),
            function_starts: None,
            chained_fixups: None,
            rebase: None,
        };
        let mut has_header = false;
        let mut commands = header
            .load_commands(endian, data, 0)
            .map_err(|_| Error::Truncated("the load commands"))?;
        while let Some(command) = commands.next().map_err(|_| COMMANDS)? {
            match command.variant().map_err(|_| COMMANDS)? {
                LoadCommandVariant::Segment64(segment, sections) => {
                    let mut plan = SegmentPlan {
                        address: segment.vmaddr.get(endian),
                        memory_size: segment.vmsize.get(endian),
                        file_offset: segment.fileoff.get(endian),
                        file_size: segment.filesize.get(endian),
                        executable: segment
                            .initprot
                            .get(endian)
                            .contains(macho::VM_PROT_EXECUTE),
                    };
                    found.segment_addresses.push(plan.address);
                    if plan.file_offset == 0 && plan.file_size > 0 {
                        found.header_address = plan.address;
                        has_header = true;
                    }
                    if segment.segname.starts_with(b"__LINKEDIT\0") {
                        found.linkedit_address = plan.address;
                    }
                    use object::read::macho::Segment as _;
                    for section in segment.sections(endian, sections).map_err(|_| COMMANDS)? {
                        let instructions =
                            macho::S_ATTR_PURE_INSTRUCTIONS | macho::S_ATTR_SOME_INSTRUCTIONS;
                        let start = section.addr(endian);
                        let end = start.checked_add(section.size(endian)).ok_or(COMMANDS)?;
                        if section.flags(endian).intersects(instructions) && end > start {
                            found.code.push(start..end);
                        }
                        match section.section_type(endian) {
                            macho::S_LAZY_SYMBOL_POINTERS => found.lazy_slots.push(start..end),
                            // The file fills its last page with zeros where these variables are,
                            // which says nothing about them.
                            macho::S_ZEROFILL
                            | macho::S_GB_ZEROFILL
                            | macho::S_THREAD_LOCAL_ZEROFILL => {
                                let stored = start.saturating_sub(plan.address);
                                plan.file_size = plan.file_size.min(stored);
                            }
                            _ => {}
                        }
                    }
                    // The first page is reserved, never loaded.
                    if plan.memory_size > 0
                        && (plan.file_size > 0 || segment.initprot.get(endian).0 != 0)
                    {
                        found.segments.push(plan);
                    }
                }
                LoadCommandVariant::LinkeditData(part) => {
                    let range = Some((part.dataoff.get(endian), part.datasize.get(endian)));
                    match command.cmd() {
                        macho::LC_FUNCTION_STARTS => found.function_starts = range,
                        macho::LC_DYLD_CHAINED_FIXUPS => found.chained_fixups = range,
                        _ => {}
                    }
                }
                LoadCommandVariant::Uuid(identity) => found.build_id = Some(identity.uuid),
                LoadCommandVariant::DyldInfo(info) => {
                    found.rebase =
                        Some((info.rebase_off.get(endian), info.rebase_size.get(endian)));
                }
                _ => {}
            }
        }
        if !has_header {
            return Err(Error::Malformed("Mach-O file without a first segment"));
        }
        in_order(&mut found.code)?;
        in_order(&mut found.lazy_slots)?;
        Ok(found)
    }

    /// The segments that hold data, without the tables for the loader.
    pub(crate) fn data_segments(&self) -> impl Iterator<Item = &SegmentPlan> {
        self.segments
            .iter()
            .filter(|plan| !plan.executable && plan.address != self.linkedit_address)
    }

    /// For a process, `stored` is its data as the file holds it, if the file is still there.
    pub(crate) fn tables(&self, layout: &Layout, stored: Option<&StoredData>) -> Result<Tables> {
        for range in &self.code {
            let size = usize::try_from(range.end - range.start).unwrap_or(usize::MAX);
            layout
                .bytes(range.start, size)
                .ok_or(Error::Malformed("section outside its segment"))?;
        }
        let part = self
            .function_starts
            .ok_or(Error::Malformed("Mach-O file without function starts"))?;
        let (pointers, pointer_coverage) = self.pointers(layout, stored)?;
        Ok(Tables {
            code: self.code.clone(),
            functions: self.functions(linkedit(layout, part)?)?,
            pointers,
            pointer_coverage,
            build_id: self.build_id.map(Into::into),
        })
    }

    /// The starts are stored as the distance from one to the next.
    fn functions(&self, starts: &[u8]) -> Result<Vec<Function>> {
        const BROKEN: Error = Error::Malformed("function starts");
        let mut cursor = Cursor(starts);
        let mut functions: Vec<Function> = Vec::new();
        let mut regions = self.code.iter().peekable();
        let mut address = self.header_address;
        while !cursor.0.is_empty() {
            let distance = cursor.uleb().ok_or(BROKEN)?;
            if distance == 0 {
                break;
            }
            address = address.checked_add(distance).ok_or(BROKEN)?;
            while regions.next_if(|region| region.end <= address).is_some() {}
            let region = regions
                .peek()
                .filter(|region| region.contains(&address))
                .ok_or(BROKEN)?;
            if let Some(last) = functions.last_mut() {
                last.end = last.end.min(Address(address));
            }
            functions.push(Function {
                start: Address(address),
                end: Address(region.end),
            });
        }
        Ok(functions)
    }

    fn pointers(
        &self,
        layout: &Layout,
        stored: Option<&StoredData>,
    ) -> Result<(Pointers, PointerCoverage)> {
        let mut collector = Collector::new(layout);
        let mut coverage = PointerCoverage::Complete;
        if let Some(part) = self.chained_fixups {
            let table = chained::Table {
                address: layout
                    .address_of_offset(FileOffset(u64::from(part.0)))
                    .map_or(0, |address| address.0),
                data: linkedit(layout, part)?,
            };
            let start = self.header_address;
            if !layout.is_process() {
                let word = |slot| u64_at(layout.bytes(slot, 8)?, 0);
                chained::read(start, table, &word, &mut collector)?;
            } else if let Some(stored) = stored {
                let word = |slot| stored_word(stored, slot);
                chained::read(start, table, &word, &mut collector)?;
            } else {
                self.scan_memory(&mut collector);
                coverage = PointerCoverage::AlignedOnly;
            }
        } else if let Some(part) = self.rebase {
            let program = linkedit(layout, part)?;
            rebase::read(
                layout,
                &self.segment_addresses,
                &self.lazy_slots,
                program,
                &mut collector,
            )?;
        }
        Ok((collector.finish(), coverage))
    }

    /// Every aligned word of the data that points into the image.
    fn scan_memory(&self, collector: &mut Collector<'_>) {
        for plan in self.data_segments() {
            let end = plan.address + plan.file_size;
            for slot in (plan.address..end).step_by(8) {
                collector.insert(slot, 0);
            }
        }
    }
}

fn stored_word(stored: &StoredData, slot: u64) -> Option<u64> {
    stored.iter().find_map(|(address, bytes)| {
        u64_at(bytes, usize::try_from(slot.checked_sub(*address)?).ok()?)
    })
}

fn linkedit(layout: &Layout, (offset, size): Part) -> Result<&[u8]> {
    if size == 0 {
        return Ok(&[]);
    }
    layout
        .address_of_offset(FileOffset(u64::from(offset)))
        .and_then(|address| layout.bytes(address.0, size as usize))
        .ok_or(Error::Truncated("the tables for the loader"))
}

/// Sorts the address ranges of sections, so that they can be searched.
fn in_order(ranges: &mut [Range<u64>]) -> Result<()> {
    ranges.sort_by_key(|range| range.start);
    if ranges.windows(2).any(|pair| pair[0].end > pair[1].start) {
        return Err(Error::Malformed("sections that overlap"));
    }
    Ok(())
}
