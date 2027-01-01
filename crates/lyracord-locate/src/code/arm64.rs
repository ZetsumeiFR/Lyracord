use std::collections::BTreeSet;

use super::{
    Comparison, Condition, Control, Extension, Instruction, Load, Offset, Operation, Place,
    Register,
};

/// X0 to X7. X8 is the place of a large result, which holds no function yet.
pub(super) const ARGUMENTS: &[u8] = &[0, 1, 2, 3, 4, 5, 6, 7];

/// X0 to X18 and X30: what a called function may change.
const CHANGED_BY_CALL: u32 = 0x4007_ffff;

/// As a number of a register: the stack pointer, or zero.
const NONE: u8 = 31;

pub(super) fn read(code: &[u8], start: u64) -> Vec<Instruction> {
    words(code, start)
        .map(|(word, address)| {
            let (control, changed_by_call) = control(word, address);
            let operation = operation(word, address);
            Instruction {
                address,
                next: address + 4,
                operation,
                changed: (changed(word) | changed_by_call) & !(1 << NONE),
                keeps_comparison: keeps_comparison(word),
                control,
            }
        })
        .collect()
}

/// The addresses that `ADRP` and `ADD` can form together in any order of the code, copies included. `None`
/// when there are more than `most`.
pub(super) fn joined_halves(code: &[u8], start: u64, most: u64) -> Option<Vec<u64>> {
    let mut pages: [BTreeSet<u64>; 32] = Default::default();
    for (word, address) in words(code, start) {
        if is(word, 0x9f00_0000, 0x9000_0000) {
            pages[usize::from(field(word, 0))].insert(page(word, address));
        }
    }
    let copies: BTreeSet<_> = words(code, start)
        .filter(|(word, _)| is(*word, 0xffe0_ffe0, 0xaa00_03e0))
        .map(|(word, _)| (usize::from(field(word, 16)), usize::from(field(word, 0))))
        .collect();
    let mut is_complete = false;
    while !is_complete {
        is_complete = true;
        for (from, to) in &copies {
            let copied: Vec<_> = pages[*from].difference(&pages[*to]).copied().collect();
            is_complete &= copied.is_empty();
            pages[*to].extend(copied);
        }
    }
    let sums: BTreeSet<_> = words(code, start)
        .filter(|(word, _)| is(*word, 0xff80_0000, 0x9100_0000))
        .map(|(word, _)| (usize::from(field(word, 5)), amount(word)))
        .collect();
    let count: usize = sums.iter().map(|(from, _)| pages[*from].len()).sum();
    let joined = sums
        .iter()
        .flat_map(|(from, amount)| pages[*from].iter().map(move |page| page + amount));
    (count as u64 <= most).then(|| joined.collect())
}

fn words(code: &[u8], start: u64) -> impl Iterator<Item = (u32, u64)> {
    let words = code.as_chunks::<4>().0.iter();
    words
        .zip((start..).step_by(4))
        .map(|(word, address)| (u32::from_le_bytes(*word), address))
}

fn is(word: u32, mask: u32, value: u32) -> bool {
    word & mask == value
}

fn field(word: u32, at: u32) -> u8 {
    (word >> at & 31) as u8
}

fn register(word: u32, at: u32) -> Option<Register> {
    Some(field(word, at))
        .filter(|number| *number != NONE)
        .map(Register)
}

/// A signed number in the instruction.
fn signed(word: u32, from: u32, bits: u32) -> i64 {
    i64::from((word << (32 - from - bits)).cast_signed() >> (32 - bits))
}

/// The distance in `ADR` and `ADRP`.
fn distance(word: u32) -> i64 {
    signed(word, 5, 19) << 2 | i64::from(word >> 29 & 3)
}

fn page(word: u32, address: u64) -> u64 {
    (address & !0xfff).wrapping_add_signed(distance(word) << 12)
}

/// The number that `ADD` adds.
fn amount(word: u32) -> u64 {
    u64::from(word >> 10 & 0xfff) << ((word >> 22 & 1) * 12)
}

/// Where the instruction leads, and the registers that a function it calls may change.
fn control(word: u32, address: u64) -> (Control, u32) {
    let to = |from, bits| address.wrapping_add_signed(signed(word, from, bits) * 4);
    let control = if is(word, 0xfc00_0000, 0x1400_0000) {
        Control::Jump(to(0, 26))
    } else if is(word, 0xfc00_0000, 0x9400_0000) || is(word, 0xffff_fc1f, 0xd63f_0000) {
        // BL, BLR.
        return (Control::Call, CHANGED_BY_CALL);
    } else if is(word, 0xff00_0010, 0x5400_0000) || is(word, 0x7e00_0000, 0x3400_0000) {
        // B.cond, CBZ, CBNZ.
        let condition = match (word >> 24, word & 15) {
            (0x54, 2) => Condition::NotBelow,
            (0x54, 3) => Condition::Below,
            (0x54, 8) => Condition::Above,
            (0x54, 9) => Condition::NotAbove,
            _ => Condition::Other,
        };
        Control::Branch {
            target: to(5, 19),
            condition,
        }
    } else if is(word, 0x7e00_0000, 0x3600_0000) {
        // TBZ, TBNZ.
        Control::Branch {
            target: to(5, 14),
            condition: Condition::Other,
        }
    } else if word == 0xd65f_03c0 {
        Control::Return
    } else if is(word, 0xffff_fc1f, 0xd61f_0000) {
        register(word, 5).map_or(Control::Unknown, Control::JumpToRegister)
    } else if is(word, 0xffe0_001f, 0xd420_0000) || is(word, 0xffff_0000, 0) {
        // BRK, UDF.
        Control::Stop
    } else if is(word, 0xffc0_0000, 0xd500_0000) || !is(word, 0x1c00_0000, 0x1400_0000) {
        // System instructions, and everything that is no branch or exception.
        Control::Next
    } else {
        Control::Unknown
    };
    (control, 0)
}

/// The registers that an instruction may change, apart from a call. An instruction names them in the same few
/// places, so for one that is not known all of these count.
fn changed(word: u32) -> u32 {
    let bit = |at| 1 << field(word, at);
    match word >> 25 & 15 {
        // Calculations have one result.
        0b1000 | 0b1001 | 0b0101 | 0b1101 => bit(0),
        // Branches have none, reads of system registers one.
        0b1010 | 0b1011 => {
            if is(word, 0xffc0_0000, 0xd500_0000) {
                bit(0)
            } else {
                0
            }
        }
        // Loads and stores: the values, the address when it is written back, and the state of exclusive
        // ones. Most have a constant distance or an index and change one or two values.
        0b0100 | 0b0110 | 0b1100 | 0b1110 => {
            let is_vector = word >> 26 & 1 == 1;
            let is_literal = is(word, 0x3b00_0000, 0x1800_0000);
            let is_scaled = is(word, 0x3b00_0000, 0x3900_0000);
            let is_indexed = is(word, 0x3b20_0c00, 0x3820_0800);
            let is_near = is(word, 0x3b20_0400, 0x3800_0000);
            let is_pair = is(word, 0x3a00_0000, 0x2800_0000);
            let is_written_back = is_pair && word >> 23 & 1 == 1;
            let is_store = if is_pair {
                word >> 22 & 1 == 0
            } else {
                !is_literal && word >> 22 & 3 == 0
            };
            let values = match (is_vector || is_store, is_pair) {
                (true, _) => 0,
                (false, true) => bit(0) | bit(10),
                (false, false) => bit(0),
            };
            if is_literal || is_scaled || is_indexed || is_near || is_pair && !is_written_back {
                values
            } else if is_written_back || is(word, 0x3b20_0400, 0x3800_0400) {
                values | bit(5)
            } else {
                bit(0) | bit(5) | bit(10) | bit(16)
            }
        }
        // Vector and floating-point instructions change a general register only in some forms.
        0b0111 | 0b1111 => {
            let stays_in_vectors = is(word, 0x9f20_0000, 0x0e20_0000)
                || is(word, 0x9f00_0000, 0x0f00_0000)
                || is(word, 0xde00_0000, 0x5e00_0000)
                || is(word, 0xff00_0000, 0x1f00_0000)
                || is(word, 0xff20_0000, 0x1e20_0000) && word >> 10 & 63 != 0;
            if stays_in_vectors { 0 } else { bit(0) }
        }
        _ => u32::MAX,
    }
}

/// Only what is known to leave the flags alone: branches by name, loads and stores, addresses, and the forms
/// of calculations that set none.
fn keeps_comparison(word: u32) -> bool {
    is(word, 0xfc00_0000, 0x1400_0000)
        || is(word, 0xff00_0010, 0x5400_0000)
        || is(word, 0x7c00_0000, 0x3400_0000)
        || is(word, 0x0a00_0000, 0x0800_0000)
        || is(word, 0x1f00_0000, 0x1000_0000)
        // ADD and SUB without S, with a number or a register.
        || is(word, 0x3f00_0000, 0x1100_0000)
        || is(word, 0x3f00_0000, 0x0b00_0000)
        // MOVZ, MOVN, MOVK and the bit fields; then AND, ORR and EOR.
        || is(word, 0x1f00_0000, 0x1300_0000)
        || is(word, 0x1f80_0000, 0x1280_0000)
        || (is(word, 0x1f80_0000, 0x1200_0000) || is(word, 0x1f00_0000, 0x0a00_0000))
            && word >> 29 & 3 != 3
}

fn operation(word: u32, address: u64) -> Operation {
    known_operation(word, address)
        .or_else(|| comparison(word).map(Operation::Compare))
        .or_else(|| limited(word))
        .unwrap_or(Operation::Other)
}

/// CMP of a register with a number.
fn comparison(word: u32) -> Option<Comparison> {
    if !is(word, 0x7f80_001f, 0x7100_001f) {
        return None;
    }
    Some(Comparison {
        register: register(word, 5)?,
        bits: if word >> 31 == 1 { 64 } else { 32 },
        with: amount(word),
    })
}

/// Calculations with half a register, which make the other half zero, and bit fields.
fn limited(word: u32) -> Option<Operation> {
    let to = register(word, 0)?;
    let (first, last) = (word >> 16 & 63, word >> 10 & 63);
    let highest = if is(word, 0x7f80_0000, 0x5300_0000) && first <= last {
        // UBFX, and LSR by a number.
        u64::MAX >> (63 - (last - first))
    } else if is(word, 0xffff_8000, 0x1200_0000) || is(word, 0xffff_0000, 0x9240_0000) {
        // AND with the lowest bits.
        u64::MAX >> (63 - last)
    } else if is(word, 0x9f00_0000, 0x1100_0000)
        || is(word, 0x9e00_0000, 0x1200_0000)
        || is(word, 0x9e00_0000, 0x0a00_0000)
        || is(word, 0x9fe0_0000, 0x1a80_0000)
        || is(word, 0x9f00_0000, 0x1b00_0000)
    {
        // ADD, SUB, moves of numbers, bit fields, AND, ORR, EOR, CSEL, MADD.
        u64::from(u32::MAX)
    } else {
        return None;
    };
    Some(Operation::Limited { to, highest })
}

fn known_operation(word: u32, address: u64) -> Option<Operation> {
    if is(word, 0xfe40_0000, 0xa840_0000) {
        // LDP of two whole registers.
        let base = Place::Register(register(word, 5)?);
        return Some(Operation::LoadPair {
            to: [register(word, 0), register(word, 10)],
            load: Load {
                base,
                index: None,
                distance: signed(word, 15, 7).cast_unsigned().wrapping_mul(8),
                size: 8,
                is_signed: false,
            },
        });
    }
    let to = register(word, 0)?;
    Some(if is(word, 0x9f00_0000, 0x9000_0000) {
        Operation::Form {
            to,
            address: page(word, address),
        }
    } else if is(word, 0x9f00_0000, 0x1000_0000) {
        let address = address.wrapping_add_signed(distance(word));
        Operation::Form { to, address }
    } else if is(word, 0xff80_0000, 0x9100_0000) {
        let from = register(word, 5)?;
        Operation::Move {
            to,
            from,
            distance: amount(word),
        }
    } else if is(word, 0xffe0_ffe0, 0xaa00_03e0) {
        let from = register(word, 16)?;
        Operation::Copy {
            to,
            from,
            extension: Extension::None,
        }
    } else if is(word, 0xffe0_ffe0, 0x2a00_03e0) {
        let from = register(word, 16)?;
        Operation::Copy {
            to,
            from,
            extension: Extension::Zero { bytes: 4 },
        }
    } else if is(word, 0xffff_fc00, 0x9340_7c00) {
        // SXTW.
        let from = register(word, 5)?;
        Operation::Copy {
            to,
            from,
            extension: Extension::Sign32,
        }
    } else if is(word, 0xff00_0000, 0x8b00_0000) {
        let (extension, factor) = second_operand(word)?;
        Operation::Sum {
            to,
            first: register(word, 5)?,
            second: register(word, 16)?,
            extension,
            factor,
        }
    } else {
        Operation::Load {
            to,
            load: load(word)?,
        }
    })
}

/// What `ADD` does to its second register first.
fn second_operand(word: u32) -> Option<(Extension, u32)> {
    let is_extended = word >> 21 & 1 == 1;
    if !is_extended {
        let is_left = word >> 22 & 3 == 0;
        let factor = 1_u32.checked_shl(word >> 10 & 63)?;
        return is_left.then_some((Extension::None, factor));
    }
    Some((extension(word)?, 1 << (word >> 10 & 7)))
}

/// What happens to a register with an index first.
fn extension(word: u32) -> Option<Extension> {
    Some(match word >> 13 & 7 {
        0 => Extension::Zero { bytes: 1 },
        1 => Extension::Zero { bytes: 2 },
        2 => Extension::Zero { bytes: 4 },
        3 | 7 => Extension::None,
        6 => Extension::Sign32,
        _ => return None,
    })
}

/// Loads of one general register, with an index or a constant distance.
fn load(word: u32) -> Option<Load> {
    let size = 1_u8 << (word >> 30);
    let is_signed = match (word >> 22 & 3, size) {
        (1, _) => false,
        (2, 1 | 2 | 4) => true,
        _ => return None,
    };
    let base = Place::Register(register(word, 5)?);
    let (index, distance) = if is(word, 0x3f20_0c00, 0x3820_0800) {
        let is_multiplied = word >> 12 & 1 == 1;
        let index = Offset {
            register: register(word, 16)?,
            extension: extension(word)?,
            factor: if is_multiplied { size.into() } else { 1 },
        };
        (Some(index), 0)
    } else if is(word, 0x3f00_0000, 0x3900_0000) {
        (None, u64::from(word >> 10 & 0xfff) * u64::from(size))
    } else if is(word, 0x3f20_0c00, 0x3800_0000) {
        (None, signed(word, 12, 9).cast_unsigned())
    } else {
        return None;
    };
    Some(Load {
        base,
        index,
        distance,
        size,
        is_signed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(word: u32) -> Instruction {
        read(&word.to_le_bytes(), 0x1000)[0]
    }

    #[test]
    fn what_is_not_followed_names_all_it_changes() {
        let changed = |word| one(word).changed().map(Register::index).collect::<Vec<_>>();
        let nothing: [usize; 0] = [];
        assert_eq!(changed(0x9b0a_2509), [9], "madd x9, x8, x10, x9");
        assert_eq!(changed(0xf840_8509), [8, 9], "ldr x9, [x8], #8");
        assert_eq!(changed(0xf900_0109), nothing, "str x9, [x8]");
        assert_eq!(changed(0xf800_8d09), [8], "str x9, [x8, #8]!");
        assert_eq!(changed(0x9e66_0009), [9], "fmov x9, d0");
        assert_eq!(changed(0x6e20_8429), nothing, "add v9.16b, v1.16b, v0.16b");
        assert_eq!(changed(0xc8ea_fd09), [8, 9, 10], "casal x10, x9, [x8]");
        let all: Vec<_> = (0..31).collect();
        assert_eq!(changed(0x04bf_5029), all, "rdvl x9, #1, which is not known");
        let call: Vec<_> = (0..=18).chain([30]).collect();
        assert_eq!(changed(0x9400_0000), call, "bl");
    }

    #[test]
    fn what_proves_the_size_of_an_index() {
        let compare = |register, bits, with| {
            Operation::Compare(Comparison {
                register: Register(register),
                bits,
                with,
            })
        };
        let limited = |highest| Operation::Limited {
            to: Register(8),
            highest,
        };
        for (word, operation) in [
            (0x7100_151f, compare(8, 32, 5)),      // cmp w8, #5
            (0xf100_151f, compare(8, 64, 5)),      // cmp x8, #5
            (0x7140_051f, compare(8, 32, 0x1000)), // cmp w8, #1, lsl #12
            (0x6b09_011f, Operation::Other),       // cmp w8, w9
            (0x3100_151f, Operation::Other),       // cmn w8, #5
            (0x1200_0928, limited(7)),             // and w8, w9, #7
            (0x9240_0928, limited(7)),             // and x8, x9, #7
            (0x121d_7128, limited(0xffff_ffff)),   // and w8, w9, #0xfffffff8
            (0x927d_f128, Operation::Other),       // and x8, x9, #0xfffffffffffffff8
            (0x531c_7d28, limited(15)),            // lsr w8, w9, #28
            (0xd37c_fd28, limited(15)),            // lsr x8, x9, #60
            (0x531d_7128, limited(0xffff_ffff)),   // lsl w8, w9, #3
            (0x5100_0528, limited(0xffff_ffff)),   // sub w8, w9, #1
            (0xd100_0528, Operation::Other),       // sub x8, x9, #1
            (0x7a45_1908, Operation::Other),       // ccmp w8, #5, #8, ne
        ] {
            assert_eq!(one(word).operation, operation, "{word:#x}");
        }
        for (word, keeps) in [
            (0x2a09_03e8, true),  // mov w8, w9
            (0x9000_0008, true),  // adrp x8
            (0xf940_0108, true),  // ldr x8, [x8]
            (0x5100_0528, true),  // sub w8, w9, #1
            (0x5400_0008, true),  // b.hi
            (0x7100_0528, false), // subs w8, w9, #1
            (0x6a09_0108, false), // ands w8, w8, w9
            (0x7200_0928, false), // ands w8, w9, #7
            (0x7a45_1908, false), // ccmp
            (0x9400_0000, false), // bl
            (0x1e60_2020, false), // fcmp d1, d0
        ] {
            assert_eq!(one(word).keeps_comparison, keeps, "{word:#x}");
        }
        for (word, condition) in [
            (0x5400_0002, Condition::NotBelow),
            (0x5400_0003, Condition::Below),
            (0x5400_0008, Condition::Above),
            (0x5400_0009, Condition::NotAbove),
            (0x5400_000c, Condition::Other),
            (0x3400_0008, Condition::Other), // cbz w8
        ] {
            let target = 0x1000;
            assert_eq!(one(word).control, Control::Branch { target, condition });
        }
    }

    #[test]
    fn a_way_on_that_is_not_known_is_said() {
        assert_eq!(
            one(0xd61f_0100).control,
            Control::JumpToRegister(Register(8))
        );
        assert_eq!(one(0xd65f_03c0).control, Control::Return);
        assert_eq!(one(0xd65f_0100).control, Control::Unknown, "ret x8");
        assert_eq!(one(0xd71f_0909).control, Control::Unknown, "braa x8, x9");
        assert_eq!(one(0xd69f_03e0).control, Control::Unknown, "eret");
        assert_eq!(one(0xd400_0001).control, Control::Unknown, "svc");
    }
}
