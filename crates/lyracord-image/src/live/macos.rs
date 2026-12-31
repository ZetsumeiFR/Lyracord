use std::fs::File;
use std::os::unix::fs::FileExt;

use mach2::kern_return::KERN_SUCCESS;
use mach2::traps::mach_task_self;
use mach2::vm::{mach_vm_read_overwrite, mach_vm_region};
use mach2::vm_prot::{VM_PROT_READ, VM_PROT_WRITE};
use mach2::vm_region::{VM_REGION_BASIC_INFO_64, vm_region_basic_info_64};
use object::LittleEndian;
use object::macho::MachHeader64;

use super::{Headers, Program, Region};
use crate::bytes::u32_at;
use crate::error::{Error, Result};
use crate::macho;

unsafe extern "C" {
    /// The header of the main program, from `crt_externs.h`. It asks the loader for no list, so
    /// other libraries may come and go meanwhile.
    safe fn _NSGetMachExecuteHeader() -> *const MachHeader64<LittleEndian>;
}

/// Finds the main program.
///
/// # Safety
/// As for `Image::current_process`.
pub(crate) unsafe fn main_program() -> Result<Program> {
    let start = _NSGetMachExecuteHeader() as u64;
    let regions = regions(start)?;
    let fixed = size_of::<MachHeader64<LittleEndian>>();
    // SAFETY: passed on to the caller.
    let header = unsafe { in_place(&regions, start, fixed) }?;
    let size = u32_at(header, SIZE_OF_COMMANDS).ok_or(Error::Truncated("the Mach-O header"))?;
    // SAFETY: passed on to the caller.
    let commands = unsafe { in_place(&regions, start, fixed + size as usize) }?;
    let headers = macho::Headers::parse(commands)?;
    let bias = start.wrapping_sub(headers.header_address);
    let stored = if headers.chained_fixups.is_some() {
        stored_data(commands, &headers)
    } else {
        None
    };
    Ok(Program {
        headers: Headers::Macho(headers, stored),
        bias,
        regions,
    })
}

/// The position of `sizeofcmds` in the header.
const SIZE_OF_COMMANDS: usize = 20;

/// Memory of the program that is mapped, readable and not writable.
///
/// # Safety
/// It has to stay so for as long as the result is used.
unsafe fn in_place(regions: &[Region], start: u64, length: usize) -> Result<&'static [u8]> {
    if super::writable(regions, start..start.saturating_add(length as u64))? {
        return Err(Error::Process("its header can be written"));
    }
    // SAFETY: the system listed the whole range as mapped, readable and not writable, and the
    // caller promises that it stays so.
    Ok(unsafe { std::slice::from_raw_parts(start as *const u8, length) })
}

/// The data segments as the program's file holds them. `None` when the file cannot be read or is
/// not the one in memory, for example after an update: its header, which includes the UUID of the
/// build, has to be the same byte for byte. [`crate::PointerCoverage`] tells the caller.
fn stored_data(commands: &[u8], headers: &macho::Headers) -> Option<macho::StoredData> {
    headers.build_id?;
    let path = std::env::current_exe().ok()?;
    // Opening a pipe would wait for its other end.
    if !std::fs::metadata(&path).ok()?.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let read = |offset, length| {
        let mut bytes = vec![0; length];
        file.read_exact_at(&mut bytes, offset).ok().map(|()| bytes)
    };
    if read(0, commands.len())? != commands {
        return None;
    }
    headers
        .data_segments()
        .map(|plan| {
            let bytes = read(plan.file_offset, usize::try_from(plan.file_size).ok()?)?;
            Some((plan.address, bytes))
        })
        .collect()
}

/// The mapped regions from an address on, as far as a program can reach.
fn regions(start: u64) -> Result<Vec<Region>> {
    let limit = start.saturating_add(u64::from(u32::MAX));
    let mut regions = Vec::new();
    let mut address = start;
    while address < limit {
        let (mut size, mut object, mut count) = (0, 0, vm_region_basic_info_64::count());
        let mut info = vm_region_basic_info_64::default();
        // SAFETY: every pointer is to a local variable, and the flavor, the type of `info` and
        // `count` belong together. The call only asks about memory and touches none of it.
        let result = unsafe {
            mach_vm_region(
                mach_task_self(),
                &raw mut address,
                &raw mut size,
                VM_REGION_BASIC_INFO_64,
                (&raw mut info).cast(),
                &raw mut count,
                &raw mut object,
            )
        };
        // No further region: the end of the address space.
        if result != KERN_SUCCESS || size == 0 {
            break;
        }
        let end = address
            .checked_add(size)
            .ok_or(Error::Process("unexpected region"))?;
        regions.push(Region {
            range: address..end,
            readable: info.protection & VM_PROT_READ != 0,
            writable: info.protection & VM_PROT_WRITE != 0,
        });
        address = end;
    }
    Ok(regions)
}

/// Copies memory that other threads may be writing, through the system: a part that is no longer
/// mapped gives an error instead of a fault.
pub(super) fn copy(address: u64, length: usize) -> Result<Box<[u8]>> {
    let mut bytes = vec![0_u8; length];
    let mut copied = 0;
    // SAFETY: the destination is a local buffer of exactly this length. The system checks the
    // source and returns an error when any of it is not mapped or not readable.
    let result = unsafe {
        mach_vm_read_overwrite(
            mach_task_self(),
            address,
            length as u64,
            bytes.as_mut_ptr() as u64,
            &raw mut copied,
        )
    };
    if result != KERN_SUCCESS || copied != length as u64 {
        return Err(Error::Memory(std::io::Error::other(format!(
            "mach error {result}"
        ))));
    }
    Ok(bytes.into_boxed_slice())
}
