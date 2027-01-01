//! Calculations with vectors and fractions, and the moves between both kinds of registers.

use super::super::{field, is};
use super::{all, made, of, vector};
use crate::code::flow::{Flow, Registers};

pub(super) fn with_vectors(word: u32) -> Option<Flow> {
    let (to, first) = (vector(field(word, 0)), vector(field(word, 5)));
    let (to_general, from_general) = (of(word, 0), of(word, 5));
    // FMOV and the conversions between both kinds, without and with a fixed point.
    let converts = is(word, 0x5f20_fc00, 0x1e20_0000) || is(word, 0x5f20_0000, 0x1e00_0000);
    Some(if converts {
        match (word >> 16 & 7, word >> 19 & 3) {
            // Into the upper half, which leaves the lower one.
            (7, 1) => made(all([from_general, to]), to),
            (2 | 3 | 7, _) => made(from_general, to),
            _ => made(first, to_general),
        }
    } else if is(word, 0xbfe0_fc00, 0x0e00_0c00) {
        // DUP from a general register.
        made(from_general, to)
    } else if is(word, 0xffe0_fc00, 0x4e00_1c00) {
        // INS from one.
        made(all([from_general, to]), to)
    } else if is(word, 0xbfe0_ec00, 0x0e00_2c00) {
        // SMOV and UMOV.
        made(first, to_general)
    } else if is(word, 0xff20_fc07, 0x1e20_2000) || is(word, 0xff20_0c00, 0x1e20_0400) {
        // FCMP, also with zero, and FCCMP.
        let has_zero = is(word, 0xff20_fc0f, 0x1e20_2008);
        let second = vector(field(word, 16));
        let read = if has_zero {
            first
        } else {
            all([first, second])
        };
        made(read, Registers::default())
    } else {
        made(vector_sources(word), to)
    })
}

/// The vectors that an instruction for vectors alone reads. What is there before counts where it stays in part. For a
/// group that is not listed, all that it could name.
fn vector_sources(word: u32) -> Registers {
    let [old, first, third, second] = [0, 5, 10, 16].map(|place| vector(field(word, place)));
    let two = all([first, second]);
    // Those for one number have the same form as those for several, but for this bit.
    let form = word & !(1 << 28);
    let has_upper_half = word >> 30 & 1 == 1 && word >> 28 & 1 == 0;
    let with_old = |keeps: bool, read: Registers| if keeps { all([read, old]) } else { read };
    if is(word, 0x5f00_0000, 0x1f00_0000) {
        // FMADD and its kind.
        all([two, third])
    } else if is(word, 0x5f20_1c00, 0x1e20_1000) {
        // FMOV of a number.
        Registers::default()
    } else if is(word, 0x5f20_7c00, 0x1e20_4000) {
        first
    } else if is(word, 0x5f20_0800, 0x1e20_0800) {
        // Two sources, and FCSEL.
        two
    } else if is(form, 0x8ff8_0400, 0x0f00_0400) {
        // MOVI and its kind. ORR and BIC change what is there.
        let kind = word >> 12 & 15;
        with_old(kind < 12 && kind & 1 == 1, Registers::default())
    } else if is(form, 0x8f80_0400, 0x0f00_0400) {
        // Shifts by a number. Some add to what is there, insert into it, or fill the upper half.
        let kind = word >> 11 & 31;
        let inserts = word >> 29 & 1 == 1 && matches!(kind, 8 | 10);
        let adds = matches!(kind, 2 | 6);
        let is_narrowing = (16..20).contains(&kind) && has_upper_half;
        with_old(inserts || adds || is_narrowing, first)
    } else if is(form, 0x8f20_0400, 0x0e20_0400) {
        // Three of one size.
        let kind = word >> 11 & 31;
        let selects = kind == 3 && word >> 29 & 1 == 1 && word >> 22 & 3 != 0;
        with_old(selects || matches!(kind, 18 | 25 | 29), two)
    } else if is(form, 0x8f20_0c00, 0x0e20_0000) {
        // Three of different sizes.
        let adds = matches!(word >> 12 & 15, 5 | 7 | 8 | 9 | 10 | 11);
        let is_narrowing = matches!(word >> 12 & 15, 4 | 6) && has_upper_half;
        with_old(adds || is_narrowing, two)
    } else if is(form, 0x8f3e_0c00, 0x0e20_0800) {
        // One source.
        let kind = word >> 12 & 31;
        let is_narrowing = matches!(kind, 18 | 20 | 22) && has_upper_half;
        with_old(is_narrowing || matches!(kind, 3 | 6), first)
    } else if is(form, 0x8f3e_0c00, 0x0e30_0800) {
        first
    } else if is(word, 0xbf20_8c00, 0x0e00_0800) || is(word, 0xbf20_8400, 0x2e00_0000) {
        // ZIP, UZP, TRN and EXT.
        two
    } else if is(word, 0xbf20_8c00, 0x0e00_0000) {
        // TBL and TBX look things up in up to four vectors that follow each other.
        let more = (1..=(word >> 13 & 3) as u8).map(|more| vector(field(word, 5) + more));
        let list = more.fold(two, |list, one| all([list, one]));
        with_old(word >> 12 & 1 == 1, list)
    } else if is(word, 0xbfe0_fc00, 0x0e00_0400) || is(word, 0xffe0_fc00, 0x5e00_0400) {
        // DUP of a part.
        first
    } else if is(form, 0x8f00_0400, 0x0f00_0000) {
        // With a part of the second one, where multiplications do not add.
        let only_multiplies = matches!(word >> 12 & 15, 8..=13);
        with_old(!only_multiplies, two)
    } else {
        all([old, first, second, third])
    }
}
