//! The older form of fixups: a small program that names every slot. The slots hold their target.

use std::ops::Range;

use object::macho as format;

use crate::bytes::{Cursor, u64_at};
use crate::error::{Error, Result};
use crate::layout::{Layout, range_at};
use crate::pointers::Collector;

const BROKEN: Error = Error::Malformed("rebase instructions");

pub(super) fn read(
    layout: &Layout,
    segments: &[u64],
    lazy_slots: &[Range<u64>],
    program: &[u8],
    collector: &mut Collector<'_>,
) -> Result<()> {
    let mut cursor = Cursor(program);
    let mut slot = 0_u64;
    while let Some(byte) = cursor.byte() {
        let immediate = byte & format::REBASE_IMMEDIATE_MASK;
        let mut number = || cursor.uleb().ok_or(BROKEN);
        // How many slots follow, and how far apart beyond their own size.
        let (count, gap) = match format::RebaseOpcode(byte & format::REBASE_OPCODE_MASK) {
            format::REBASE_OPCODE_DONE => break,
            format::REBASE_OPCODE_SET_TYPE_IMM => {
                if immediate != format::REBASE_TYPE_POINTER.0 {
                    return Err(Error::Unsupported("rebasing of anything but pointers"));
                }
                continue;
            }
            format::REBASE_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB => {
                let segment = segments.get(usize::from(immediate)).ok_or(BROKEN)?;
                slot = segment.wrapping_add(number()?);
                continue;
            }
            format::REBASE_OPCODE_ADD_ADDR_ULEB => {
                slot = slot.wrapping_add(number()?);
                continue;
            }
            format::REBASE_OPCODE_ADD_ADDR_IMM_SCALED => {
                slot = slot.wrapping_add(u64::from(immediate) * 8);
                continue;
            }
            format::REBASE_OPCODE_DO_REBASE_IMM_TIMES => (u64::from(immediate), 0),
            format::REBASE_OPCODE_DO_REBASE_ULEB_TIMES => (number()?, 0),
            format::REBASE_OPCODE_DO_REBASE_ADD_ADDR_ULEB => (1, number()?),
            format::REBASE_OPCODE_DO_REBASE_ULEB_TIMES_SKIPPING_ULEB => (number()?, number()?),
            _ => return Err(BROKEN),
        };
        // The collector ends this loop when a file asks for more slots than it can hold.
        for _ in 0..count {
            collector.visit(slot)?;
            let stored = layout.bytes(slot, 8).and_then(|bytes| u64_at(bytes, 0));
            if let Some(target) = stored
                && range_at(lazy_slots, slot).is_none()
            {
                collector.insert(slot, target);
            }
            slot = slot.wrapping_add(8).wrapping_add(gap);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::read;
    use crate::error::Error;
    use crate::layout::{Layout, SegmentPlan};
    use crate::pointers::Collector;

    /// The slots that a program names, in an image of 16 slots that all point to its start.
    fn slots(program: &[u8]) -> Result<Vec<u32>, Error> {
        const START: u64 = 0x1_0000_0000;
        let plan = SegmentPlan {
            address: START,
            memory_size: 128,
            file_offset: 0,
            file_size: 128,
            executable: false,
        };
        let layout = Layout::from_file(START.to_le_bytes().repeat(16), vec![plan])?;
        let mut collector = Collector::new(&layout);
        read(
            &layout,
            &[0, START],
            std::slice::from_ref(&(START + 120..START + 128)),
            program,
            &mut collector,
        )?;
        Ok(collector.finish().iter().map(|(slot, _)| slot).collect())
    }

    #[test]
    fn follows_each_instruction() {
        // Pointers in segment 1 from offset 8: two in a row, skip 1 slot, one with a gap of 16,
        // two with gaps of 8, then the end.
        let program = [0x11, 0x21, 8, 0x52, 0x41, 0x70, 16, 0x80, 2, 8, 0x00, 0x51];
        assert_eq!(slots(&program).unwrap(), [8, 16, 32, 56, 72]);
        assert_eq!(slots(&[0x21, 0, 0x30, 24, 0x60, 2]).unwrap(), [24, 32]);
        assert_eq!(
            slots(&[0x21, 112, 0x52]).unwrap(),
            [112],
            "the last slot is an import"
        );
    }

    #[test]
    fn refuses_what_an_image_cannot_hold() {
        // 2^63 slots at the same place, as far as the gap wraps around.
        let endless = [
            0x21, 0, 0x60, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f,
        ];
        assert!(matches!(slots(&endless), Err(Error::Malformed(_))));
        assert!(
            matches!(slots(&[0x22, 0, 0x51]), Err(Error::Malformed(_))),
            "no such segment"
        );
        assert!(matches!(slots(&[0x12]), Err(Error::Unsupported(_))));
        assert!(
            matches!(slots(&[0x21, 0x80]), Err(Error::Malformed(_))),
            "cut number"
        );
    }
}
