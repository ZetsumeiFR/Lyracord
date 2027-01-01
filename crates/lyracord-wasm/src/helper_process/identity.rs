//! Which code a process runs, in the words of macOS: the hash of the code directory. The kernel
//! checks every page of a signed program against that directory and ends the program when one
//! does not fit, so equal hashes mean equal code.
use sha2::{Digest, Sha256};
use std::io;

pub(super) type CodeHash = [u8; 20];

const MACHO_64: u32 = 0xfeed_facf;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const SIGNATURE: u32 = 0xfade_0cc0;
const CODE_DIRECTORY: u32 = 0xfade_0c02;
const HASH_TYPE_SHA256: u8 = 2;

/// The hash of a signed 64-bit program, or `None` when it has no SHA-256 code directory.
pub(super) fn of_file(file: &[u8]) -> Option<CodeHash> {
    let little = |at: usize| Some(u32::from_le_bytes(*file.get(at..)?.first_chunk()?));
    if little(0)? != MACHO_64 {
        return None;
    }
    let mut at = 32;
    let signature = (0..little(16)?).find_map(|_| {
        let here = at;
        at += little(here + 4)? as usize;
        (little(here)? == LC_CODE_SIGNATURE).then(|| little(here + 8))?
    })?;
    let signature = file.get(signature as usize..)?;
    let big = |at: usize| Some(u32::from_be_bytes(*signature.get(at..)?.first_chunk()?));
    if big(0)? != SIGNATURE {
        return None;
    }
    (0..big(8)? as usize).find_map(|index| {
        let start = big(12 + 8 * index + 4)? as usize;
        let directory = signature.get(start..start + big(start + 4)? as usize)?;
        (big(start)? == CODE_DIRECTORY && *directory.get(37)? == HASH_TYPE_SHA256)
            .then(|| Sha256::digest(directory).first_chunk().copied())?
    })
}

#[allow(unsafe_code)]
pub(super) fn of_process(pid: u32) -> io::Result<CodeHash> {
    unsafe extern "C" {
        fn csops(pid: i32, operation: u32, data: *mut libc::c_void, size: usize) -> i32;
    }
    const CS_OPS_CDHASH: u32 = 5;
    let mut hash = CodeHash::default();
    // SAFETY: this operation writes exactly the 20 bytes it is given.
    if unsafe {
        csops(
            pid as i32,
            CS_OPS_CDHASH,
            hash.as_mut_ptr().cast(),
            hash.len(),
        )
    } != 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(hash)
}
