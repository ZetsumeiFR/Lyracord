//! Decoding of A64 words and the decision about an entry, at chosen addresses. Runs on every host.

use super::decode::{Field, Insn, Literal, decode, is_landing_pad};
use super::{REACH, TRAMPOLINE, build, prepare};
use crate::HookError;
use crate::plan::Placement;

const PC: u64 = 0x1_0000_4000;

#[test]
fn decodes_each_relative_form_with_its_target() {
    let cases = [
        (
            0x1400_0002,
            Insn::Branch {
                link: false,
                target: PC + 8,
            },
        ),
        (
            0x97ff_ffff,
            Insn::Branch {
                link: true,
                target: PC - 4,
            },
        ),
        (
            0x5400_0080,
            Insn::Conditional {
                word: 0x5400_0080,
                field: Field::Imm19,
                target: PC + 16,
            },
        ),
        (
            0xb400_0040,
            Insn::Conditional {
                word: 0xb400_0040,
                field: Field::Imm19,
                target: PC + 8,
            },
        ),
        (
            0x3718_0060,
            Insn::Conditional {
                word: 0x3718_0060,
                field: Field::Imm14,
                target: PC + 12,
            },
        ),
        (
            0x1000_0081,
            Insn::Adr {
                rd: 1,
                target: PC + 16,
            },
        ),
        (
            0xb000_0001,
            Insn::Adrp {
                rd: 1,
                target: PC + 0x1000,
            },
        ),
        (
            0x5800_0041,
            Insn::Literal {
                word: 0x5800_0041,
                kind: Literal::X,
                target: PC + 8,
            },
        ),
        (
            0x9c00_0081,
            Insn::Literal {
                word: 0x9c00_0081,
                kind: Literal::Q,
                target: PC + 16,
            },
        ),
        (
            0x9800_0041,
            Insn::Literal {
                word: 0x9800_0041,
                kind: Literal::SignedW,
                target: PC + 8,
            },
        ),
        (0xd63f_0020, Insn::CallRegister { rn: 1 }),
        (0xd63f_083f, Insn::AuthenticatedCall(0xd63f_083f)),
        (0x7400_0000, Insn::Unknown(0x7400_0000)),
        (0x9100_1c00, Insn::Plain(0x9100_1c00)),
        (0xd65f_03c0, Insn::Plain(0xd65f_03c0)),
    ];
    for (word, expected) in cases {
        assert_eq!(decode(word, PC), expected, "{word:#010x}");
    }
    assert!(is_landing_pad(0xd503_245f), "bti c");
    assert!(!is_landing_pad(0xd503_233f), "paciasp moves with its frame");
}

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

#[test]
fn bti_stays_and_the_trampoline_resumes_after_the_moved_word() {
    // bti c; cbz x0, +8; ret; ret
    let code = bytes(&[0xd503_245f, 0xb400_0040, 0xd65f_03c0, 0xd65f_03c0]);
    let entry = prepare(&code, PC, 0x4000).expect("the entry can be hooked");
    assert_eq!((entry.keep, entry.moved_len), (4, 4));
    assert!(entry.window.lo >= PC + 4 - REACH && entry.window.hi <= PC + 4 + REACH);
    let page = PC + 0x8_0000;
    let built = build(
        &entry,
        Placement {
            pc: PC,
            page,
            detour: 0xdead_bee0,
        },
    )
    .expect("it builds");
    assert_eq!(
        built.patch,
        0x1400_0000_u32
            .wrapping_add(((page - PC - 4) / 4) as u32)
            .to_le_bytes()
    );
    let word = |at: usize| u32::from_le_bytes(built.bytes[at..at + 4].try_into().expect("a word"));
    let base = page + TRAMPOLINE as u64;
    assert_eq!(
        word(TRAMPOLINE),
        0xd503_24df,
        "the trampoline starts with a landing pad"
    );
    assert_eq!(
        decode(word(TRAMPOLINE + 4), base + 4).reference(),
        Some(PC + 12),
        "cbz keeps its target"
    );
    assert_eq!(
        decode(word(TRAMPOLINE + 8), base + 8),
        Insn::Branch {
            link: false,
            target: PC + 8
        }
    );
    assert_eq!(
        u64::from_le_bytes(built.bytes[8..16].try_into().expect("relay literal")),
        0xdead_bee0
    );
}

#[test]
fn malformed_entries_are_refused() {
    assert_eq!(
        prepare(&[0; 3], PC, 0x4000).err(),
        Some(HookError::TooShort {
            needed: 4,
            available: 3
        })
    );
    assert_eq!(
        prepare(&bytes(&[0xd503_245f]), PC, 0x4000).err(),
        Some(HookError::TooShort {
            needed: 8,
            available: 4
        })
    );
    let loop_to_entry = bytes(&[0xf100_0400, 0x54ff_ffe1, 0xd65f_03c0]);
    assert_eq!(
        prepare(&loop_to_entry, PC, 0x4000).err(),
        Some(HookError::BranchIntoPatch { from: 4, to: 0 })
    );
    let recursion = bytes(&[0xd100_0400, 0x97ff_ffff, 0xd65f_03c0]);
    assert!(
        prepare(&recursion, PC, 0x4000).is_ok(),
        "a call to the entry is a recursion, not a loop"
    );
}
