//! Encodes the few A64 words the trampoline needs, with a literal pool for absolute addresses.

use super::decode::{Field, Literal};

/// x16 (IP0): free at a function entry, which AAPCS64 lets veneers clobber between call and entry.
pub(crate) const SCRATCH: u32 = 16;
/// x30, the link register.
pub(crate) const LINK: u32 = 30;
/// `br x16`
pub(crate) const BR_SCRATCH: u32 = 0xd61f_0200;
/// `orr x16, xzr, x<n>` without n: `mov x16, x<n>`.
pub(crate) const MOV_SCRATCH: u32 = 0xaa00_03f0;
/// `bti jc`: a landing pad for both calls and jumps.
pub(crate) const LANDING_PAD: u32 = 0xd503_24df;

/// The low `bits` of `value` if it fits in that many bits as a signed number.
fn signed(value: i64, bits: u32) -> Option<u32> {
    let limit = 1_i64 << (bits - 1);
    if !(-limit..limit).contains(&value) {
        return None;
    }
    u32::try_from(value.cast_unsigned() & ((1 << bits) - 1)).ok()
}

/// The distance in words from `from` to `to`, when it is a whole number of words.
fn words(from: u64, to: u64) -> Option<i64> {
    let distance = to.wrapping_sub(from).cast_signed();
    (distance % 4 == 0).then_some(distance / 4)
}

/// `word` with its word-offset field at bit 5, `bits` wide, set to reach `to` from `from`.
pub(crate) fn retarget(word: u32, bits: u32, from: u64, to: u64) -> Option<u32> {
    let value = signed(words(from, to)?, bits)?;
    let mask = ((1 << bits) - 1) << 5;
    Some(word & !mask | value << 5)
}

/// `b` from `from` to `to`.
pub(crate) fn branch(from: u64, to: u64) -> Option<u32> {
    Some(0x1400_0000 | signed(words(from, to)?, 26)?)
}

fn adr_form(op: u32, rd: u32, value: i64) -> Option<u32> {
    let immediate = signed(value, 21)?;
    Some(op | (immediate & 3) << 29 | (immediate >> 2) << 5 | rd)
}

/// `adr x<rd>, to` placed at `from`.
pub(crate) fn adr(rd: u32, from: u64, to: u64) -> Option<u32> {
    adr_form(0x1000_0000, rd, to.wrapping_sub(from).cast_signed())
}

/// `adrp x<rd>, page` placed at `from`.
pub(crate) fn adrp(rd: u32, from: u64, page: u64) -> Option<u32> {
    adr_form(
        0x9000_0000,
        rd,
        page.wrapping_sub(from & !0xfff).cast_signed() >> 12,
    )
}

/// The conditional branch with the opposite condition, skipping the next two words; `None` for
/// B.AL and B.NV, which always branch.
pub(crate) fn skip_unless(word: u32, field: Field) -> Option<u32> {
    let flipped = if word & 0xff00_0000 == 0x5400_0000 {
        if word & 0xe == 0xe {
            return None;
        }
        word ^ 1
    } else {
        word ^ 1 << 24 // CBZ and CBNZ, TBZ and TBNZ differ in bit 24
    };
    retarget(flipped, field.bits(), 0, 12)
}

/// The load of `kind` into register `rt` from the address in x16.
pub(crate) fn load_from_scratch(kind: Literal, rt: u32) -> u32 {
    let opcode = match kind {
        Literal::W => 0xb940_0000,
        Literal::X => 0xf940_0000,
        Literal::SignedW => 0xb980_0000,
        Literal::Prefetch => 0xf980_0000,
        Literal::S => 0xbd40_0000,
        Literal::D => 0xfd40_0000,
        Literal::Q => 0x3dc0_0000,
    };
    opcode | SCRATCH << 5 | rt
}

/// Words placed from `base`, followed by an 8-byte aligned pool of 64-bit literals.
pub(crate) struct Assembler {
    base: u64,
    words: Vec<u32>,
    pool: Vec<u64>,
    loads: Vec<(usize, usize)>,
}

impl Assembler {
    pub(crate) fn new(base: u64) -> Self {
        Self {
            base,
            words: Vec::new(),
            pool: Vec::new(),
            loads: Vec::new(),
        }
    }

    /// The address of the next word.
    pub(crate) fn pc(&self) -> u64 {
        self.base + 4 * self.words.len() as u64
    }

    pub(crate) fn word(&mut self, word: u32) {
        self.words.push(word);
    }

    /// `ldr x<rt>, =value`.
    pub(crate) fn load(&mut self, rt: u32, value: u64) {
        self.loads.push((self.words.len(), self.pool.len()));
        self.pool.push(value);
        self.words.push(0x5800_0000 | rt);
    }

    /// A jump to `target`: `b` when in reach, else through x16.
    pub(crate) fn jump(&mut self, target: u64) {
        if let Some(word) = branch(self.pc(), target) {
            self.word(word);
        } else {
            self.load(SCRATCH, target);
            self.word(BR_SCRATCH);
        }
    }

    /// The bytes, with each literal load pointing at its pool entry.
    pub(crate) fn finish(mut self) -> Vec<u8> {
        let pool_start = (self.words.len() * 4).next_multiple_of(8);
        for &(index, entry) in &self.loads {
            let distance = (pool_start + 8 * entry - 4 * index) / 4;
            let distance = u32::try_from(distance).expect("a pool within one page");
            self.words[index] |= distance << 5;
        }
        let mut bytes: Vec<u8> = self
            .words
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect();
        bytes.resize(pool_start, 0);
        bytes.extend(self.pool.iter().flat_map(|value| value.to_le_bytes()));
        bytes
    }
}
