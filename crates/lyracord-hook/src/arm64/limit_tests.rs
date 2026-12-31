//! Each A64 immediate at its exact limits, the last replaced word, and the words whose signature
//! depends on their address. Runs on every host.

use super::decode::{Field, decode};
use super::{emit, prepare};
use crate::HookError;

/// Not aligned to 4 KiB, so that ADRP has to drop the low bits of its own address.
const PC: u64 = 0x10_0000_4ffc;

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

#[test]
fn every_immediate_reaches_exactly_its_limits() {
    type Encode = fn(u64) -> Option<u32>;
    // Bits of the immediate, bytes per step, base of the target, encoder.
    let forms: [(&str, u32, i64, u64, Encode); 8] = [
        ("b", 26, 4, PC, |to| emit::branch(PC, to)),
        ("b.eq", 19, 4, PC, |to| {
            emit::retarget(0x5400_0000, Field::Imm19.bits(), PC, to)
        }),
        ("cbz", 19, 4, PC, |to| {
            emit::retarget(0xb400_0000, Field::Imm19.bits(), PC, to)
        }),
        ("tbz", 14, 4, PC, |to| {
            emit::retarget(0x3600_0000, Field::Imm14.bits(), PC, to)
        }),
        ("tbnz", 14, 4, PC, |to| {
            emit::retarget(0x3700_0000, Field::Imm14.bits(), PC, to)
        }),
        ("ldr literal", 19, 4, PC, |to| {
            emit::retarget(0x5800_0000, 19, PC, to)
        }),
        ("adr", 21, 1, PC, |to| emit::adr(1, PC, to)),
        ("adrp", 21, 0x1000, PC & !0xfff, |to| emit::adrp(1, PC, to)),
    ];
    for (name, bits, step, base, encode) in forms {
        let limit = 1_i64 << (bits - 1);
        for steps in [-limit, -limit + 1, -1, 0, 1, limit - 1] {
            let to = base.wrapping_add_signed(steps * step);
            let word = encode(to).unwrap_or_else(|| panic!("{name}: {steps} steps are in reach"));
            assert_eq!(decode(word, PC).reference(), Some(to), "{name}: {steps}");
        }
        for steps in [-limit - 1, limit] {
            let to = base.wrapping_add_signed(steps * step);
            assert_eq!(encode(to), None, "{name}: {steps} steps are out of reach");
        }
    }
}

#[test]
fn branches_are_refused_up_to_the_last_replaced_word_and_no_further() {
    // add x0, x0, #1; b to the word under test; the same behind bti c.
    let branch_to = |code: &[u32], to: usize| {
        let from = PC + 4 * code.len() as u64;
        let mut code = code.to_vec();
        code.push(emit::branch(from, PC + to as u64).expect("near"));
        prepare(&bytes(&code), PC, 0x4000).err()
    };
    let (plain, landing) = ([0x9100_0400], [0xd503_245f, 0x9100_0400]);
    let refused = |from, to| Some(HookError::BranchIntoPatch { from, to });
    assert_eq!(branch_to(&plain, 0), refused(4, 0));
    assert_eq!(branch_to(&plain, 4), None, "the first word that stays");
    assert_eq!(branch_to(&landing, 0), refused(8, 0));
    assert_eq!(branch_to(&landing, 4), refused(8, 4));
    assert_eq!(branch_to(&landing, 8), None, "the first word that stays");
}

#[test]
fn words_that_sign_with_their_own_address_are_refused_at_the_entry_only() {
    for (name, word) in [
        ("paciasppc", 0xdac1_a3fe),
        ("pacibsppc", 0xdac1_a7fe),
        ("pacnbiasppc", 0xdac1_83fe),
        ("pacnbibsppc", 0xdac1_87fe),
        ("autiasppc", 0xf380_001f),
        ("autibsppc", 0xf3a0_003f),
        ("pacm", 0xd503_24ff),
    ] {
        let entry = prepare(&bytes(&[word, 0xd65f_03c0]), PC, 0x4000);
        assert!(
            matches!(entry.err(), Some(HookError::Unmovable { offset: 0, .. })),
            "{name} cannot move"
        );
        let later = prepare(&bytes(&[0x9100_0400, word, 0xd65f_03c0]), PC, 0x4000);
        assert!(later.is_ok(), "{name} may stay where it is");
    }
    // retaasppc is in the branch group and unknown, so it is refused anywhere.
    let ret = prepare(&bytes(&[0x9100_0400, 0x5500_001f]), PC, 0x4000);
    assert_eq!(ret.err(), Some(HookError::Undecodable { offset: 4 }));
}
