//! ELF for x86_64. Only what is loaded into memory is used, so a file and a process are read
//! the same way; section headers are not loaded and are ignored.

mod functions;
mod relocations;

use object::LittleEndian;
use object::elf::{self, FileHeader64, ProgramHeader64};
use object::read::elf::{FileHeader as _, ProgramHeader as _};

use crate::bytes::u32_at;
use crate::error::{Error, Result};
use crate::image::{PointerCoverage, Tables};
use crate::layout::{Layout, SegmentPlan};

pub(crate) type ProgramHeader = ProgramHeader64<LittleEndian>;

/// The parts of an ELF file that its program headers name.
pub(crate) struct Headers {
    pub(crate) segments: Vec<SegmentPlan>,
    dynamic: Option<(u64, u64)>,
    function_table: Option<(u64, u64)>,
    /// Address, size and alignment.
    notes: Vec<(u64, u64, u64)>,
}

impl Headers {
    pub(crate) fn from_file(data: &[u8]) -> Result<Self> {
        let header = FileHeader64::<LittleEndian>::parse(data)
            .map_err(|_| Error::Unsupported("an ELF file that is not 64-bit, or is cut short"))?;
        let endian = header
            .endian()
            .map_err(|_| Error::Unsupported("a big-endian ELF file"))?;
        if header.e_machine(endian) != elf::EM_X86_64 {
            return Err(Error::Unsupported(
                "an ELF file for another processor than x86_64",
            ));
        }
        if header.e_type(endian) != elf::ET_DYN {
            return Err(Error::Unsupported(
                "an ELF file that is not position-independent",
            ));
        }
        let headers = header
            .program_headers(endian, data)
            .map_err(|_| Error::Truncated("the program headers"))?;
        Ok(Self::from_program_headers(headers))
    }

    pub(crate) fn from_program_headers(headers: &[ProgramHeader]) -> Self {
        let endian = LittleEndian;
        let range = |kind| {
            headers
                .iter()
                .find(|header| header.p_type(endian) == kind)
                .map(|header| (header.p_vaddr(endian), header.p_filesz(endian)))
        };
        let segments = headers
            .iter()
            .filter(|header| header.p_type(endian) == elf::PT_LOAD && header.p_memsz(endian) > 0)
            .map(|header| SegmentPlan {
                address: header.p_vaddr(endian),
                memory_size: header.p_memsz(endian),
                file_offset: header.p_offset(endian),
                file_size: header.p_filesz(endian),
                executable: header.p_flags(endian).contains(elf::PF_X),
            })
            .collect();
        let notes = headers
            .iter()
            .filter(|header| header.p_type(endian) == elf::PT_NOTE)
            // Real files have two or three. A file with thousands would list the same notes again.
            .take(16)
            .map(|header| {
                (
                    header.p_vaddr(endian),
                    header.p_filesz(endian),
                    header.p_align(endian),
                )
            })
            .collect();
        Self {
            notes,
            segments,
            dynamic: range(elf::PT_DYNAMIC),
            function_table: range(elf::PT_GNU_EH_FRAME),
        }
    }

    pub(crate) fn tables(&self, layout: &Layout) -> Result<Tables> {
        let part = |range: Option<(u64, u64)>, missing, truncated| {
            let (address, size) = range.ok_or(Error::Malformed(missing))?;
            let size = usize::try_from(size).map_err(|_| Error::Truncated(truncated))?;
            layout
                .bytes(address, size)
                .ok_or(Error::Truncated(truncated))
        };
        let table_address = self.function_table.map_or(0, |(address, _)| address);
        let table = part(
            self.function_table,
            "ELF file without .eh_frame_hdr",
            ".eh_frame_hdr",
        )?;
        let dynamic = part(
            self.dynamic,
            "ELF file without a dynamic section",
            "the dynamic section",
        )?;
        let code = layout
            .contents()
            .filter(|(plan, _)| plan.executable)
            .map(|(plan, bytes)| plan.address..plan.address + bytes.len() as u64)
            .collect();
        Ok(Tables {
            code,
            functions: functions::read(layout, table_address, table)?,
            pointers: relocations::read(layout, dynamic)?,
            pointer_coverage: PointerCoverage::Complete,
            build_id: self.build_id(layout),
        })
    }

    fn build_id(&self, layout: &Layout) -> Option<Box<[u8]>> {
        self.notes.iter().find_map(|&(address, size, align)| {
            let notes = layout.bytes(address, usize::try_from(size).ok()?)?;
            build_id_note(notes, if align == 8 { 8 } else { 4 })
        })
    }
}

/// The content of the build id note. Each note has three sizes and kinds, a name and a content,
/// both filled up to the alignment.
fn build_id_note(mut notes: &[u8], align: usize) -> Option<Box<[u8]>> {
    loop {
        let name_size = u32_at(notes, 0)? as usize;
        let size = u32_at(notes, 4)? as usize;
        let kind = elf::NoteType(u32_at(notes, 8)?);
        let name = notes.get(12..)?.get(..name_size)?;
        let start = (12 + name_size).next_multiple_of(align);
        let content = notes.get(start..)?.get(..size)?;
        if name == b"GNU\0" && kind == elf::NT_GNU_BUILD_ID && !content.is_empty() {
            return Some(content.into());
        }
        notes = notes.get((start + size).next_multiple_of(align)..)?;
    }
}
