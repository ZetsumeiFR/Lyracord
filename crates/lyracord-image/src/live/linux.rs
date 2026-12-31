use std::ffi::{c_int, c_void};
use std::fs::File;
use std::os::unix::fs::FileExt;

use super::{Headers, Program, Region};
use crate::elf;
use crate::error::{Error, Result};

/// Finds the main program: the loader always lists it first.
///
/// # Safety
/// As for `Image::current_process`.
pub(crate) unsafe fn main_program() -> Result<Program> {
    let mut found: Option<(u64, Vec<elf::ProgramHeader>)> = None;
    // SAFETY: the callback matches the declared type, and gets the pointer to `found` that it
    // expects. It runs only before the call returns, while the loader holds its lock.
    unsafe { libc::dl_iterate_phdr(Some(first), (&raw mut found).cast()) };
    let (bias, headers) = found.ok_or(Error::Process("the loader lists no program"))?;
    Ok(Program {
        headers: Headers::Elf(elf::Headers::from_program_headers(&headers)),
        bias,
        regions: regions()?,
    })
}

unsafe extern "C" fn first(
    info: *mut libc::dl_phdr_info,
    _size: usize,
    found: *mut c_void,
) -> c_int {
    // SAFETY: the loader passes a valid entry for the length of this call, with a pointer to the
    // program headers it has loaded itself and their number. `found` comes from `main_program`.
    // Both header types have the layout of the ELF format, and the one used here needs no
    // alignment. The headers are copied before the call returns.
    unsafe {
        let info = &*info;
        if !info.dlpi_phdr.is_null() {
            let headers = std::slice::from_raw_parts(
                info.dlpi_phdr.cast::<elf::ProgramHeader>(),
                usize::from(info.dlpi_phnum),
            );
            *found.cast::<Option<(u64, Vec<elf::ProgramHeader>)>>() =
                Some((info.dlpi_addr, headers.to_vec()));
        }
    }
    // Anything but zero ends the listing.
    1
}

fn regions() -> Result<Vec<Region>> {
    let maps = std::fs::read("/proc/self/maps").map_err(Error::Memory)?;
    // A path can hold any bytes; only the two columns before it matter.
    maps.split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(|line| parse_region(line).ok_or(Error::Process("unexpected line in /proc/self/maps")))
        .collect()
}

fn parse_region(line: &[u8]) -> Option<Region> {
    let mut columns = line.split(|byte| *byte == b' ');
    let (range, rights) = (str::from_utf8(columns.next()?).ok()?, columns.next()?);
    let (start, end) = range.split_once('-')?;
    Some(Region {
        range: u64::from_str_radix(start, 16).ok()?..u64::from_str_radix(end, 16).ok()?,
        readable: rights.first() == Some(&b'r'),
        writable: rights.get(1) == Some(&b'w'),
    })
}

/// Copies memory that other threads may be writing, through the system: a part that is no longer
/// mapped gives an error instead of a fault.
pub(super) fn copy(address: u64, length: usize) -> Result<Box<[u8]>> {
    let mut bytes = vec![0; length];
    File::open("/proc/self/mem")
        .and_then(|memory| memory.read_exact_at(&mut bytes, address))
        .map_err(Error::Memory)?;
    Ok(bytes.into_boxed_slice())
}
