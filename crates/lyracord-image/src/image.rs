use std::ops::Range;
use std::path::Path;

use memchr::memmem::Finder;

use crate::code::{self, Use};
use crate::error::{Error, Result};
use crate::layout::{Address, FileOffset, Layout, MemoryAddress, range_at};
use crate::pointers::Pointers;
use crate::{elf, live, macho};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Architecture {
    X86_64,
    Arm64,
}

/// The code of one function, `end` excluded. In a Mach-O image the end is where the next
/// function starts, so it includes the padding between them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Function {
    pub start: Address,
    pub end: Address,
}

/// What a format reader finds besides the segments.
pub(crate) struct Tables {
    /// Where the instructions are, in address order.
    pub(crate) code: Vec<Range<u64>>,
    /// In order of their start.
    pub(crate) functions: Vec<Function>,
    pub(crate) pointers: Pointers,
    pub(crate) pointer_coverage: PointerCoverage,
    pub(crate) build_id: Option<Box<[u8]>>,
}

/// Whether the list of pointer slots can miss some.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerCoverage {
    /// The slots are those that the program itself declares.
    Complete,
    /// Only slots at multiples of eight were found, by looking for values that point into the
    /// image. This happens for a running macOS program whose file is gone or was replaced: the
    /// loader overwrites the list of slots in memory.
    AlignedOnly,
}

/// A program file or the running program. All answers use the addresses the linker assigned, so
/// the same question gets the same answer from both.
///
/// Nothing is refreshed: an image of the running program holds its writable data as it was when
/// the image was made.
pub struct Image {
    architecture: Architecture,
    layout: Layout,
    tables: Tables,
}

impl Image {
    /// Reads a program file. The image has its own copy, so the file may change afterwards.
    ///
    /// # Errors
    /// When the file cannot be read, is damaged, or is of an unsupported kind.
    pub fn open(path: impl AsRef<Path>) -> std::result::Result<Self, Error> {
        let path = path.as_ref();
        let failed = |source| Error::Open {
            path: path.to_owned(),
            source,
        };
        // Opening a pipe would wait for its other end.
        if !std::fs::metadata(path).map_err(failed)?.is_file() {
            return Err(Error::NotAFile {
                path: path.to_owned(),
            });
        }
        Self::from_bytes(std::fs::read(path).map_err(failed)?)
    }

    /// Reads a program file that is already in memory.
    ///
    /// # Errors
    /// When the bytes are damaged or of an unsupported kind.
    pub fn from_bytes(bytes: Vec<u8>) -> std::result::Result<Self, Error> {
        let data = bytes.as_slice();
        match data {
            [0x7f, b'E', b'L', b'F', ..] => {
                let headers = elf::Headers::from_file(data)?;
                let layout = Layout::from_file(bytes, headers.segments.clone())?;
                Self::from_elf(&headers, layout)
            }
            [0xcf, 0xfa, 0xed, 0xfe, ..] => {
                let headers = macho::Headers::parse(data)?;
                let layout = Layout::from_file(bytes, headers.segments.clone())?;
                Self::from_macho(&headers, layout, None)
            }
            [0xca, 0xfe, 0xba, 0xbe | 0xbf, ..] => Err(Error::Unsupported(
                "a universal Mach-O file; extract its arm64 part first",
            )),
            _ => Err(Error::UnknownFormat),
        }
    }

    /// Reads the main program of this process, not the library this code may be in. Code and
    /// constants are read in place; data that can change is copied once. On macOS the program's file
    /// is read as well, for what [`PointerCoverage`] describes.
    ///
    /// # Safety
    /// From this call until the image is dropped, nothing may change, unmap or re-protect the
    /// code, the constant data and the headers of the program. Do all queries and drop the image
    /// before installing hooks.
    ///
    /// # Errors
    /// When the program is of an unsupported kind or a part of it is not mapped.
    pub unsafe fn current_process() -> std::result::Result<Self, Error> {
        // SAFETY: passed on to the caller.
        let program = unsafe { live::main_program() }?;
        let contents = program.contents()?;
        match program.headers {
            live::Headers::Elf(headers) => {
                let layout =
                    Layout::from_process(headers.segments.clone(), contents, program.bias)?;
                Self::from_elf(&headers, layout)
            }
            live::Headers::Macho(headers, stored) => {
                let layout =
                    Layout::from_process(headers.segments.clone(), contents, program.bias)?;
                Self::from_macho(&headers, layout, stored.as_ref())
            }
        }
    }

    fn from_elf(headers: &elf::Headers, layout: Layout) -> Result<Self> {
        let tables = headers.tables(&layout)?;
        Ok(Self {
            architecture: Architecture::X86_64,
            layout,
            tables,
        })
    }

    fn from_macho(
        headers: &macho::Headers,
        layout: Layout,
        stored: Option<&macho::StoredData>,
    ) -> Result<Self> {
        let tables = headers.tables(&layout, stored)?;
        Ok(Self {
            architecture: Architecture::Arm64,
            layout,
            tables,
        })
    }

    pub fn architecture(&self) -> Architecture {
        self.architecture
    }

    /// What the linker wrote to tell builds apart: the build id of an ELF file, the UUID of a
    /// Mach-O file. `None` when it wrote none.
    pub fn build_id(&self) -> Option<&[u8]> {
        self.tables.build_id.as_deref()
    }

    /// Whether [`Self::pointers`], and all that uses it, can miss a slot.
    pub fn pointer_coverage(&self) -> PointerCoverage {
        self.tables.pointer_coverage
    }

    pub(crate) fn layout(&self) -> &Layout {
        &self.layout
    }

    pub(crate) fn code(&self) -> &[Range<u64>] {
        &self.tables.code
    }

    /// All functions in address order.
    pub fn functions(&self) -> &[Function] {
        &self.tables.functions
    }

    /// The function whose code holds the address.
    pub fn function_at(&self, address: Address) -> Option<Function> {
        let functions = &self.tables.functions;
        let after = functions.partition_point(|function| function.start <= address);
        functions[..after]
            .last()
            .copied()
            .filter(|function| address < function.end)
    }

    /// The stored bytes at an address. `None` where the image has none, such as in zeroed memory.
    /// In a file, a slot the loader fills holds the loader's instructions: use [`Self::pointer_at`].
    pub fn bytes(&self, address: Address, length: usize) -> Option<&[u8]> {
        self.layout.bytes(address.0, length)
    }

    /// Every place that holds these bytes, overlapping ones included. Give a string to find text.
    pub fn find(&self, needle: impl AsRef<[u8]>) -> Vec<Address> {
        let needle = needle.as_ref();
        let mut found = Vec::new();
        if needle.is_empty() {
            return found;
        }
        let finder = Finder::new(needle);
        for (plan, bytes) in self.layout.contents() {
            let mut from = 0;
            while let Some(position) = finder.find(&bytes[from..]) {
                found.push(Address(plan.address + (from + position) as u64));
                from += position + 1;
            }
        }
        found
    }

    /// The slots that hold a pointer to exactly this address.
    pub fn pointer_slots(&self, target: Address) -> Vec<Address> {
        self.layout
            .relative(target.0)
            .map_or_else(Vec::new, |target| {
                self.tables
                    .pointers
                    .slots_of(target)
                    .map(|slot| self.layout.absolute(slot))
                    .collect()
            })
    }

    /// The address in a slot, if the slot is one that [`Self::pointers`] lists. A tag or a
    /// signature is not part of it.
    pub fn pointer_at(&self, slot: Address) -> Option<Address> {
        let target = self
            .tables
            .pointers
            .target_of(self.layout.relative(slot.0)?)?;
        Some(self.layout.absolute(target))
    }

    /// The slots that the loader fills with the address of another library's symbol of this name, as the
    /// image writes it: on macOS with an underscore in front. A Mach-O image with the older fixups
    /// gives none.
    pub fn import_slots(&self, name: &str) -> Vec<Address> {
        let is_name = |address| {
            let stored = self
                .layout
                .bytes(self.layout.absolute(address).0, name.len() + 1);
            stored.is_some_and(|stored| stored == [name.as_bytes(), b"\0"].concat())
        };
        let imports = self.tables.pointers.imports();
        imports
            .filter(|(stored, _)| is_name(*stored))
            .map(|(_, slot)| self.layout.absolute(slot))
            .collect()
    }

    /// Every slot that the loader fills with a pointer into this image, and the address in it, in
    /// order of the slots. In a running program it is the address the slot held when the image was
    /// made; a variable that the program filled later is not a slot.
    pub fn pointers(&self) -> impl Iterator<Item = (Address, Address)> {
        self.tables
            .pointers
            .iter()
            .map(|(slot, target)| (self.layout.absolute(slot), self.layout.absolute(target)))
    }

    /// Reports source and target of each reference in a range of code.
    pub(crate) fn scan(&self, range: Range<u64>, report: &mut impl FnMut(u64, u64)) {
        let length = usize::try_from(range.end.saturating_sub(range.start)).unwrap_or(usize::MAX);
        if let Some(bytes) = self.layout.bytes_from(range.start) {
            code::scan(
                self.architecture,
                &bytes[..bytes.len().min(length)],
                range.start,
                &|address| self.is_code(Address(address)),
                report,
            );
        }
    }

    /// How the instruction at `source` uses `target`, which a scan reported for it.
    pub(crate) fn usage(&self, source: Address, target: Address) -> Option<Use> {
        let used = code::usage(
            self.architecture,
            self.layout.bytes_from(source.0)?,
            source.0,
        )?;
        match used {
            // On arm64 a scan reports code that a register names, or a slot, which is never in code.
            Use::Through(branch)
                if self.architecture == Architecture::Arm64 && self.is_code(target) =>
            {
                Some(Use::Direct(branch))
            }
            used => Some(used),
        }
    }

    pub(crate) fn is_code(&self, address: Address) -> bool {
        range_at(&self.tables.code, address.0).is_some()
    }

    /// Where the bytes at an address are in the file.
    pub fn file_offset(&self, address: Address) -> Option<FileOffset> {
        self.layout.file_offset(address)
    }

    pub fn address_of_offset(&self, offset: FileOffset) -> Option<Address> {
        self.layout.address_of_offset(offset)
    }

    /// Where an address is in the running program; `None` for an image read from a file.
    pub fn memory_address(&self, address: Address) -> Option<MemoryAddress> {
        self.layout.memory_address(address)
    }

    /// The image address behind a pointer of the running program, tagged or signed ones included.
    pub fn address_of_memory(&self, address: MemoryAddress) -> Option<Address> {
        self.layout.address_of_memory(address)
    }
}
