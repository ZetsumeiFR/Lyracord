//! Chained fixups: each slot holds its target and the distance to the next slot of its page. The
//! loader writes the final pointers over the chains, so they are only in the file.

use object::macho as format;

use crate::bytes::{u16_at, u32_at, u64_at};
use crate::error::{Error, Result};
use crate::pointers::Collector;

const TRUNCATED: Error = Error::Truncated("the chained fixups");
const BROKEN: Error = Error::Malformed("chained fixups");

/// Bits 36 to 43 or 43 to 50 of a slot hold a tag, which the loader puts at the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kind {
    arm64e: bool,
    /// Whether plain targets count from the start of the image. Signed ones always do.
    relative: bool,
    /// How many bits of a slot tell the import.
    import_bits: u32,
}

/// The fixups as the file stores them.
#[derive(Clone, Copy)]
pub(super) struct Table<'a> {
    pub(super) address: u64,
    pub(super) data: &'a [u8],
}

impl Table<'_> {
    /// Where the name of an import is; `None` also for a list that is packed.
    fn import_name(&self, import: u64) -> Option<u64> {
        let field = |offset| u32_at(self.data, offset).map(u64::from);
        let (list, names, count) = (field(8)?, field(12)?, field(16)?);
        let (size, is_wide) = match format::DyldChainedImportFormat(u32_at(self.data, 20)?) {
            format::DYLD_CHAINED_IMPORT => (4, false),
            format::DYLD_CHAINED_IMPORT_ADDEND => (8, false),
            format::DYLD_CHAINED_IMPORT_ADDEND64 => (16, true),
            _ => return None,
        };
        if import >= count || field(24)? != 0 {
            return None;
        }
        let entry = usize::try_from(list + import * size).ok()?;
        let name = if is_wide {
            u64_at(self.data, entry)? >> 32
        } else {
            u64::from(u32_at(self.data, entry)? >> 9)
        };
        Some(self.address + names + name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// Another library's symbol, by its place in the list of imports.
    Import(u64),
    /// Counted from the start of the image.
    Relative(u64),
    Absolute(u64),
}

fn kind(pointer_format: u16) -> Option<Kind> {
    let (arm64e, relative, import_bits) = match format::DyldChainedPtrFormat(pointer_format) {
        format::DYLD_CHAINED_PTR_64 => (false, false, 24),
        format::DYLD_CHAINED_PTR_64_OFFSET => (false, true, 24),
        format::DYLD_CHAINED_PTR_ARM64E => (true, false, 16),
        format::DYLD_CHAINED_PTR_ARM64E_USERLAND => (true, true, 16),
        format::DYLD_CHAINED_PTR_ARM64E_USERLAND24 => (true, true, 24),
        _ => return None,
    };
    Some(Kind {
        arm64e,
        relative,
        import_bits,
    })
}

/// The target in a slot, and the distance to the next one; zero ends the chain.
fn decode(kind: Kind, raw: u64) -> (Target, u64) {
    let bits = |low: u32, width: u32| raw >> low & ((1 << width) - 1);
    let plain = |target| {
        if kind.relative {
            Target::Relative(target)
        } else {
            Target::Absolute(target)
        }
    };
    if kind.arm64e {
        let (signed, import) = (bits(63, 1) == 1, bits(62, 1) == 1);
        let target = match (import, signed) {
            (true, _) => Target::Import(bits(0, kind.import_bits)),
            (false, true) => Target::Relative(bits(0, 32)),
            (false, false) => plain(bits(0, 43)),
        };
        (target, bits(51, 11) * 8)
    } else {
        let target = if bits(63, 1) == 1 {
            Target::Import(bits(0, kind.import_bits))
        } else {
            plain(bits(0, 36))
        };
        (target, bits(51, 12) * 4)
    }
}

/// `stored` gives the word that the file holds for a slot.
pub(super) fn read(
    header_address: u64,
    table: Table<'_>,
    stored: &impl Fn(u64) -> Option<u64>,
    collector: &mut Collector<'_>,
) -> Result<()> {
    let data = table.data;
    let starts = u32_at(data, 4).ok_or(TRUNCATED)? as usize;
    let image = data.get(starts..).ok_or(TRUNCATED)?;
    let count = u32_at(image, 0).ok_or(TRUNCATED)? as usize;
    let offsets = count
        .checked_mul(4)
        .and_then(|size| image.get(4..)?.get(..size))
        .ok_or(TRUNCATED)?;
    // Each page start is stored once, so all segments together have fewer than the data has bytes.
    let mut remaining_pages = data.len();
    for offset in offsets.as_chunks::<4>().0 {
        let offset = u32::from_le_bytes(*offset) as usize;
        // Zero marks a segment without fixups.
        if offset != 0 {
            let segment = image.get(offset..).ok_or(TRUNCATED)?;
            let count = usize::from(u16_at(segment, 20).ok_or(TRUNCATED)?);
            remaining_pages = remaining_pages.checked_sub(count).ok_or(BROKEN)?;
            read_segment(header_address, segment, stored, &mut |slot, target| {
                match target {
                    Some(Target::Import(import)) => {
                        if let Some(name) = table.import_name(import) {
                            collector.import(slot, name);
                        }
                    }
                    Some(Target::Relative(target)) => {
                        collector.insert(slot, header_address.wrapping_add(target));
                    }
                    Some(Target::Absolute(target)) => collector.insert(slot, target),
                    None => collector.visit(slot)?,
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}

/// Reports each slot twice: before it is read, and with its target.
fn read_segment(
    header_address: u64,
    segment: &[u8],
    stored: &impl Fn(u64) -> Option<u64>,
    report: &mut impl FnMut(u64, Option<Target>) -> Result<()>,
) -> Result<()> {
    let page_size = u64::from(u16_at(segment, 4).ok_or(TRUNCATED)?);
    let pointer_format = u16_at(segment, 6).ok_or(TRUNCATED)?;
    let kind = kind(pointer_format).ok_or(Error::Unsupported("this form of chained fixups"))?;
    let offset = u64_at(segment, 8).ok_or(TRUNCATED)?;
    let count = usize::from(u16_at(segment, 20).ok_or(TRUNCATED)?);
    let pages = segment
        .get(22..)
        .and_then(|pages| pages.get(..count * 2))
        .ok_or(TRUNCATED)?;
    let mut page = header_address.checked_add(offset).ok_or(BROKEN)?;
    for start in pages.as_chunks::<2>().0 {
        let start = u16::from_le_bytes(*start);
        if start != format::DYLD_CHAINED_PTR_START_NONE {
            let mut position = u64::from(start);
            loop {
                // A chain never leaves its page, so it ends.
                if position >= page_size {
                    return Err(BROKEN);
                }
                let slot = page.checked_add(position).ok_or(BROKEN)?;
                report(slot, None)?;
                let raw = stored(slot).ok_or(BROKEN)?;
                let (target, distance) = decode(kind, raw);
                report(slot, Some(target))?;
                if distance == 0 {
                    break;
                }
                position += distance;
            }
        }
        page = page.checked_add(page_size).ok_or(BROKEN)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Kind, Table, Target, decode, kind, read};
    use crate::bytes::u64_at;
    use crate::error::Error;
    use crate::layout::{Layout, SegmentPlan};
    use crate::pointers::Collector;

    const START: u64 = 0x1_0000_0000;

    /// The table for one segment with pages of 64 bytes, listed as often as asked.
    fn table(pointer_format: u16, page_starts: &[u16], listed: u32) -> Vec<u8> {
        let mut data = [0, 28, 0, 0, 0, 0, 0, listed]
            .map(u32::to_le_bytes)
            .concat();
        let segment = 4 + 4 * listed;
        data.extend(segment.to_le_bytes().repeat(listed as usize));
        data.extend(0_u32.to_le_bytes());
        data.extend([64, pointer_format].map(u16::to_le_bytes).concat());
        data.extend(0_u64.to_le_bytes());
        data.extend(0_u32.to_le_bytes());
        data.extend(u16::try_from(page_starts.len()).unwrap().to_le_bytes());
        data.extend(page_starts.iter().flat_map(|start| start.to_le_bytes()));
        data
    }

    /// Slots and targets, counted from the start of an image that holds these words.
    fn pointers(words: [u64; 16], table: &[u8]) -> Result<Vec<(u32, u32)>, Error> {
        Ok(collected(words, table)?.0)
    }

    /// The same, and names and slots of the imports.
    #[expect(clippy::type_complexity, reason = "two lists of pairs")]
    fn collected(
        words: [u64; 16],
        table: &[u8],
    ) -> Result<(Vec<(u32, u32)>, Vec<(u32, u32)>), Error> {
        let plan = SegmentPlan {
            address: START,
            memory_size: 128,
            file_offset: 0,
            file_size: 128,
            executable: false,
        };
        let bytes = words.map(u64::to_le_bytes).concat();
        let layout = Layout::from_file(bytes, vec![plan])?;
        let mut collector = Collector::new(&layout);
        let stored = |slot| u64_at(layout.bytes(slot, 8)?, 0);
        let table = Table {
            address: START,
            data: table,
        };
        read(START, table, &stored, &mut collector)?;
        let found = collector.finish();
        Ok((found.iter().collect(), found.imports().collect()))
    }

    /// Three kinds of lists, each with two names of which the second one is used.
    #[test]
    fn finds_the_name_of_an_import() {
        let mut words = [0; 16];
        words[2] = 1 << 63 | 1;
        for (form, entries) in [
            (1, [0x1_u32 << 9, 0x3 << 9].map(u32::to_le_bytes).concat()),
            (2, [1 << 9, 0, 3 << 9, 0].map(u32::to_le_bytes).concat()),
            (
                3,
                [1_u64 << 32, 0, 3 << 32, 0].map(u64::to_le_bytes).concat(),
            ),
        ] {
            let mut table = table(6, &[16, 0xffff], 1);
            let list = u32::try_from(table.len()).unwrap();
            table.extend(entries);
            // The names would start 64 bytes into the image.
            for (offset, value) in [(8, list), (12, 64), (16, 2), (20, form)] {
                table[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
            assert_eq!(collected(words, &table).unwrap().1, [(67, 16)], "{form}");
            table[24] = 1;
            assert_eq!(collected(words, &table).unwrap().1, [], "packed names");
            table[24] = 0;
            table[16] = 1;
            assert_eq!(collected(words, &table).unwrap().1, [], "a short list");
        }
    }

    #[test]
    fn follows_the_chain_of_each_page() {
        const NEXT_16: u64 = 4 << 51;
        let mut words = [0; 16];
        words[1] = 0x10 | NEXT_16;
        words[3] = 1 << 63 | NEXT_16; // an import
        words[5] = 0x18;
        words[8] = 0x20;
        let expected = [(8, 0x10), (40, 0x18), (64, 0x20)];
        assert_eq!(pointers(words, &table(6, &[8, 0], 1)).unwrap(), expected);
        let absolute = words.map(|word| if word & 0xff == 0 { word } else { word + START });
        assert_eq!(pointers(absolute, &table(2, &[8, 0], 1)).unwrap(), expected);
        assert_eq!(
            pointers(words, &table(6, &[0xffff, 0], 1)).unwrap(),
            [(64, 0x20)]
        );
    }

    #[test]
    fn refuses_a_table_that_does_not_fit_the_image() {
        let words = [0x7ff << 51; 16];
        let malformed = |table: &[u8]| matches!(pointers(words, table), Err(Error::Malformed(_)));
        assert!(
            malformed(&table(6, &[0], 1)),
            "a chain that leaves its page"
        );
        assert!(malformed(&table(6, &[64], 1)), "a start outside its page");
        assert!(
            malformed(&table(6, &[0xffff, 0xffff, 0], 1)),
            "a page outside the image"
        );
        assert!(
            malformed(&table(6, &[0xffff; 500], 90)),
            "one long table listed many times"
        );
        let cut = table(6, &[0], 1);
        for length in 0..cut.len() {
            assert!(
                pointers([0; 16], &cut[..length]).is_err(),
                "cut at {length}"
            );
        }
    }

    /// Values laid out by hand from the bit fields in Apple's `fixup-chains.h`.
    #[test]
    fn decodes_each_form_of_slot() {
        let plain = Kind {
            arm64e: false,
            relative: true,
            import_bits: 24,
        };
        assert_eq!(kind(6), Some(plain));
        assert_eq!(
            decode(plain, 0x0010_0000_0000_1234),
            (Target::Relative(0x1234), 8)
        );
        // A tag of 0x7f is not part of the target.
        assert_eq!(
            decode(plain, 0x0000_07f0_0000_1234),
            (Target::Relative(0x1234), 0)
        );
        assert_eq!(decode(plain, 0x8008_0000_0000_0001), (Target::Import(1), 4));

        let absolute = kind(2).unwrap();
        assert_eq!(
            decode(absolute, 0x1_0000_4000),
            (Target::Absolute(0x1_0000_4000), 0)
        );

        let signed = kind(9).unwrap();
        // Signed, key and diversity set, 3 * 8 bytes to the next.
        assert_eq!(
            decode(signed, 0x801a_1234_0000_5678),
            (Target::Relative(0x5678), 24)
        );
        assert_eq!(
            decode(signed, 0x0008_0000_0000_5678),
            (Target::Relative(0x5678), 8)
        );
        assert_eq!(
            decode(signed, 0x4000_0000_0000_0002),
            (Target::Import(2), 0)
        );
        assert_eq!(
            decode(signed, 0xc000_0000_0bcd_0002),
            (Target::Import(2), 0)
        );
        assert_eq!(kind(3), None);
    }
}
