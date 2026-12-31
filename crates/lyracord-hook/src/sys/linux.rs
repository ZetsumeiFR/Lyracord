//! Linux: anonymous trampoline pages, code patched through `/proc/self/mem`.

use std::fs::File;
use std::os::unix::fs::FileExt;

use super::{Prot, Region, SysError, System, errno};

/// The real system calls.
pub(crate) struct Native;

fn io(call: &'static str, error: &std::io::Error) -> SysError {
    SysError {
        call,
        code: error.raw_os_error().unwrap_or(0),
    }
}

/// One line of `/proc/self/maps`: `start-end perms offset dev inode path`.
fn parse_region(line: &str) -> Option<Region> {
    let mut fields = line.split_whitespace();
    let (start, end) = fields.next()?.split_once('-')?;
    let perms = fields.next()?.as_bytes();
    let bit = |index: usize, letter: u8, value: u8| {
        if perms.get(index) == Some(&letter) {
            value
        } else {
            0
        }
    };
    let prot = bit(0, b'r', Prot::READ) | bit(1, b'w', Prot::WRITE) | bit(2, b'x', Prot::EXECUTE);
    Some(Region {
        start: u64::from_str_radix(start, 16).ok()?,
        end: u64::from_str_radix(end, 16).ok()?,
        prot: Prot(prot),
    })
}

impl System for Native {
    fn page_size(&self) -> u64 {
        // SAFETY: sysconf has no preconditions.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        u64::try_from(size).expect("the page size is positive")
    }

    fn regions(&mut self) -> Result<Vec<Region>, SysError> {
        let maps = std::fs::read_to_string("/proc/self/maps")
            .map_err(|e| io("read /proc/self/maps", &e))?;
        Ok(maps.lines().filter_map(parse_region).collect())
    }

    fn map_at(&mut self, at: u64, len: u64) -> Result<bool, SysError> {
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED_NOREPLACE;
        let size = usize::try_from(len).expect("a page fits in usize");
        // SAFETY: MAP_FIXED_NOREPLACE never replaces an existing mapping, and a fresh anonymous
        // mapping aliases nothing.
        let mapped = unsafe {
            libc::mmap(
                at as *mut libc::c_void,
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                flags,
                -1,
                0,
            )
        };
        if mapped == libc::MAP_FAILED {
            return match errno() {
                libc::EEXIST | libc::ENOMEM => Ok(false),
                code => Err(SysError { call: "mmap", code }),
            };
        }
        if mapped.addr() as u64 == at {
            return Ok(true);
        }
        // A kernel without MAP_FIXED_NOREPLACE treats the address as a hint.
        // SAFETY: the mapping was just created by this call and nothing uses it.
        if unsafe { libc::munmap(mapped, size) } != 0 {
            return Err(SysError {
                call: "munmap",
                code: errno(),
            });
        }
        Ok(false)
    }

    unsafe fn unmap(&mut self, at: u64, len: u64) -> Result<(), SysError> {
        let size = usize::try_from(len).expect("a page fits in usize");
        // SAFETY: the caller guarantees the range is a trampoline page no thread runs.
        if unsafe { libc::munmap(at as *mut libc::c_void, size) } != 0 {
            return Err(SysError {
                call: "munmap",
                code: errno(),
            });
        }
        Ok(())
    }

    unsafe fn fill_code(&mut self, at: u64, len: u64, bytes: &[u8]) -> Result<(), SysError> {
        let size = usize::try_from(len).expect("a page fits in usize");
        // SAFETY: the page is mapped read-write by map_at, `bytes` fits in it, and no thread runs it.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
        // SAFETY: changes only the protection of our own page, from read-write to read-execute.
        if unsafe {
            libc::mprotect(
                at as *mut libc::c_void,
                size,
                libc::PROT_READ | libc::PROT_EXEC,
            )
        } != 0
        {
            return Err(SysError {
                call: "mprotect",
                code: errno(),
            });
        }
        Ok(())
    }

    unsafe fn overwrite(&mut self, at: u64, bytes: &[u8]) -> Result<(), SysError> {
        let memory = File::options()
            .write(true)
            .open("/proc/self/mem")
            .map_err(|e| io("open /proc/self/mem", &e))?;
        memory
            .write_all_at(bytes, at)
            .map_err(|e| io("write /proc/self/mem", &e))
    }
}
