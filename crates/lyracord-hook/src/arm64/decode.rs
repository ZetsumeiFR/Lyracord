//! Classifies A64 words by whether and how they depend on their own address.
//!
//! These forms name an address relative to the program counter: B, BL, B.cond, BC.cond, CBZ, CBNZ,
//! TBZ, TBNZ, ADR, ADRP and the literal loads (LDR, LDRSW, PRFM and the SIMD/FP LDR). With
//! FEAT_PAuth_LR some words also mix their own address into the signature of the return address:
//! PACIASPPC, PACIBSPPC and their PACNB forms, AUTIASPPC, AUTIBSPPC, and PACM, which makes the
//! next PACIASP or PACIBSP do so. Any other word of the branch, exception and system group that is not recognised is `Unknown`, so a
//! newer relative branch is refused instead of being copied unchanged.

/// What a word means for relocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Insn {
    /// Does not depend on its address; also used for calls through a register handled elsewhere.
    Plain(u32),
    /// B or BL.
    Branch {
        link: bool,
        target: u64,
    },
    /// B.cond or BC.cond, CBZ or CBNZ, TBZ or TBNZ: `word` keeps the condition and operands.
    Conditional {
        word: u32,
        field: Field,
        target: u64,
    },
    Adr {
        rd: u32,
        target: u64,
    },
    /// `target` is the 4 KiB page ADRP computes.
    Adrp {
        rd: u32,
        target: u64,
    },
    Literal {
        word: u32,
        kind: Literal,
        target: u64,
    },
    /// BLR: a call through a register.
    CallRegister {
        rn: u32,
    },
    /// BLRAA and its kin: an authenticated call.
    AuthenticatedCall(u32),
    /// PACIASPPC and its kin: signs or checks the return address with the word's own address.
    SignsAddress(u32),
    /// A branch-group word this module does not know.
    Unknown(u32),
}

/// The immediate field of a conditional branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    /// imm19 at bit 5: B.cond, CBZ, CBNZ.
    Imm19,
    /// imm14 at bit 5: TBZ, TBNZ.
    Imm14,
}

impl Field {
    pub(crate) fn bits(self) -> u32 {
        match self {
            Self::Imm19 => 19,
            Self::Imm14 => 14,
        }
    }
}

/// What a literal load reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Literal {
    W,
    X,
    SignedW,
    Prefetch,
    S,
    D,
    Q,
}

/// Sign-extends the low `bits` of `value`.
pub(crate) fn sign_extend(value: u32, bits: u32) -> i64 {
    let shift = 64 - bits;
    (i64::from(value) << shift) >> shift
}

fn field(word: u32, shift: u32, bits: u32) -> u32 {
    (word >> shift) & ((1 << bits) - 1)
}

fn plus(pc: u64, offset: i64) -> u64 {
    pc.wrapping_add_signed(offset)
}

/// Classifies the word at `pc`.
pub(crate) fn decode(word: u32, pc: u64) -> Insn {
    let imm19 = || plus(pc, sign_extend(field(word, 5, 19), 19) * 4);
    if word & 0x7c00_0000 == 0x1400_0000 {
        let target = plus(pc, sign_extend(field(word, 0, 26), 26) * 4);
        return Insn::Branch {
            link: word >> 31 == 1,
            target,
        };
    }
    if word & 0xff00_0000 == 0x5400_0000 || word & 0x7e00_0000 == 0x3400_0000 {
        return Insn::Conditional {
            word,
            field: Field::Imm19,
            target: imm19(),
        };
    }
    if word & 0x7e00_0000 == 0x3600_0000 {
        let target = plus(pc, sign_extend(field(word, 5, 14), 14) * 4);
        return Insn::Conditional {
            word,
            field: Field::Imm14,
            target,
        };
    }
    if word & 0xfe00_0000 == 0xd600_0000 {
        // Unconditional branch (register): opc 0001 is BLR, 1001 BLRAA/BLRAB.
        return match (field(word, 21, 4), word & 0xffff_fc1f == 0xd63f_0000) {
            (0b0001, true) => Insn::CallRegister {
                rn: field(word, 5, 5),
            },
            (0b0001 | 0b1001, _) => Insn::AuthenticatedCall(word),
            _ => Insn::Plain(word),
        };
    }
    let signs = word & 0xffff_dbff == 0xdac1_83fe // PACIASPPC, PACIBSPPC, PACNBIASPPC, PACNBIBSPPC
        || word & 0xffc0_001f == 0xf380_001f // AUTIASPPC, AUTIBSPPC
        || word == 0xd503_24ff; // PACM
    if signs {
        return Insn::SignsAddress(word);
    }
    if word & 0xff00_0000 == 0xd400_0000 || word & 0xffc0_0000 == 0xd500_0000 {
        return Insn::Plain(word); // exception generation, system: hints, barriers, MSR, MRS
    }
    if field(word, 26, 3) == 0b101 {
        return Insn::Unknown(word);
    }
    if word & 0x1f00_0000 == 0x1000_0000 {
        let immediate = sign_extend(field(word, 5, 19) << 2 | field(word, 29, 2), 21);
        let rd = field(word, 0, 5);
        return if word >> 31 == 0 {
            Insn::Adr {
                rd,
                target: plus(pc, immediate),
            }
        } else {
            Insn::Adrp {
                rd,
                target: plus(pc & !0xfff, immediate << 12),
            }
        };
    }
    if word & 0x3b00_0000 == 0x1800_0000 {
        let kind = match (field(word, 26, 1), field(word, 30, 2)) {
            (0, 0) => Literal::W,
            (0, 1) => Literal::X,
            (0, 2) => Literal::SignedW,
            (0, _) => Literal::Prefetch,
            (_, 0) => Literal::S,
            (_, 1) => Literal::D,
            (_, 2) => Literal::Q,
            (_, _) => return Insn::Unknown(word),
        };
        return Insn::Literal {
            word,
            kind,
            target: imm19(),
        };
    }
    Insn::Plain(word)
}

impl Insn {
    /// The address the word refers to relative to its own position, if any.
    pub(crate) fn reference(self) -> Option<u64> {
        match self {
            Self::Branch { target, .. }
            | Self::Conditional { target, .. }
            | Self::Adr { target, .. }
            | Self::Adrp { target, .. }
            | Self::Literal { target, .. } => Some(target),
            Self::Plain(_)
            | Self::CallRegister { .. }
            | Self::AuthenticatedCall(_)
            | Self::SignsAddress(_)
            | Self::Unknown(_) => None,
        }
    }
}

/// BTI with any target (`hint #32`, `#34`, `#36`, `#38`): a landing pad that stays at the entry.
pub(crate) fn is_landing_pad(word: u32) -> bool {
    word & 0xffff_ff3f == 0xd503_241f
}
