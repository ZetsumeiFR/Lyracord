//! Function bounds from the search table of `.eh_frame_hdr` and the entries it points to.

use crate::bytes::{Cursor, u32_at};
use crate::error::{Error, Result};
use crate::image::Function;
use crate::layout::{Address, Layout};

const BROKEN: Error = Error::Malformed(".eh_frame entry");

/// `DW_EH_PE_udata4`: the count of entries.
const COUNT_ENCODING: u8 = 0x03;
/// `DW_EH_PE_datarel | DW_EH_PE_sdata4`: distances from the start of the table.
const TABLE_ENCODING: u8 = 0x3b;

pub(crate) fn read(layout: &Layout, address: u64, header: &[u8]) -> Result<Vec<Function>> {
    let &[version, frame_encoding, count_encoding, table_encoding, ..] = header else {
        return Err(Error::Truncated(".eh_frame_hdr"));
    };
    // The low bits give the size of the pointer to .eh_frame, which is not needed: 4 bytes.
    let four_bytes = matches!(frame_encoding & 0x0f, 0x03 | 0x0b);
    if version != 1
        || !four_bytes
        || count_encoding != COUNT_ENCODING
        || table_encoding != TABLE_ENCODING
    {
        return Err(Error::Unsupported("this form of .eh_frame_hdr"));
    }
    let count = u32_at(header, 8).ok_or(Error::Truncated(".eh_frame_hdr"))? as usize;
    let table = count
        .checked_mul(8)
        .and_then(|size| header.get(12..)?.get(..size))
        .ok_or(Error::Truncated(".eh_frame_hdr"))?;
    let mut functions: Vec<Function> = Vec::with_capacity(count);
    let mut common = CommonEntries { layout, last: None };
    for entry in table.as_chunks::<8>().0 {
        let at = |offset| {
            u32_at(entry, offset)
                .map(|value| address.wrapping_add_signed(i64::from(value.cast_signed())))
        };
        let (start, frame) = at(0).zip(at(4)).ok_or(BROKEN)?;
        let size = common.function_size(frame)?;
        let end = start.checked_add(size).ok_or(BROKEN)?;
        if !layout.is_loaded(start) || end > layout.range().end {
            return Err(Error::Malformed("function outside the image"));
        }
        if functions.last().is_some_and(|last| last.start.0 > start) {
            return Err(Error::Malformed("order of .eh_frame_hdr"));
        }
        functions.push(Function {
            start: Address(start),
            end: Address(end),
        });
    }
    Ok(functions)
}

/// Function entries share a few common entries, which say how wide their addresses are.
struct CommonEntries<'layout> {
    layout: &'layout Layout,
    last: Option<(u64, usize)>,
}

impl CommonEntries<'_> {
    fn function_size(&mut self, frame: u64) -> Result<u64> {
        let bytes = self.layout.bytes_from(frame).ok_or(BROKEN)?;
        let distance = u32_at(bytes, 4).ok_or(BROKEN)?;
        let common = (frame + 4).checked_sub(u64::from(distance)).ok_or(BROKEN)?;
        let width = match self.last {
            Some((address, width)) if address == common => width,
            _ => {
                let bytes = self.layout.bytes_from(common).ok_or(BROKEN)?;
                let width = address_width(bytes).ok_or(BROKEN)?;
                self.last = Some((common, width));
                width
            }
        };
        let size = bytes.get(8 + width..).ok_or(BROKEN)?;
        match width {
            4 => u32_at(size, 0).map(u64::from),
            _ => crate::bytes::u64_at(size, 0),
        }
        .ok_or(BROKEN)
    }
}

/// The size of an address in the function entries that use this common entry.
fn address_width(common: &[u8]) -> Option<usize> {
    let mut cursor = Cursor(common);
    // A length, then zero, which tells a common entry from a function entry.
    cursor.take(4)?;
    if cursor.take(4)? != [0; 4] {
        return None;
    }
    let version = cursor.byte()?;
    // Real augmentation strings have at most a handful of letters.
    let window = &cursor.0[..cursor.0.len().min(16)];
    let length = window.iter().position(|byte| *byte == 0)?;
    let augmentation = cursor.take(length)?;
    cursor.take(1)?;
    cursor.uleb()?;
    // The data alignment is signed, but only its length matters here.
    cursor.uleb()?;
    if version == 1 {
        cursor.byte()?;
    } else {
        cursor.uleb()?;
    }
    let Some(letters) = augmentation.strip_prefix(b"z") else {
        return Some(8);
    };
    cursor.uleb()?;
    for letter in letters {
        match letter {
            b'R' => return pointer_width(cursor.byte()?),
            b'L' => {
                cursor.byte()?;
            }
            b'P' => {
                let encoding = cursor.byte()?;
                cursor.take(pointer_width(encoding)?)?;
            }
            b'S' | b'B' => {}
            _ => return None,
        }
    }
    Some(8)
}

fn pointer_width(encoding: u8) -> Option<usize> {
    match encoding & 0x0f {
        0x00 | 0x04 | 0x0c => Some(8),
        0x03 | 0x0b => Some(4),
        _ => None,
    }
}
