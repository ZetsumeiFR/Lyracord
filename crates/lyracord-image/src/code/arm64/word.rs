//! The fields of an instruction word.

pub(super) fn field(word: u32, low: u32, width: u32) -> u32 {
    word >> low & ((1 << width) - 1)
}

pub(super) fn signed(word: u32, low: u32, width: u32) -> i64 {
    let shift = 32 - width;
    i64::from((field(word, low, width) << shift).cast_signed() >> shift)
}

pub(super) fn is(word: u32, mask: u32, value: u32) -> bool {
    word & mask == value
}
