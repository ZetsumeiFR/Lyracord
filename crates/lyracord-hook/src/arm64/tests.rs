//! Relocation of every PC-relative A64 form, near and out of reach, at chosen addresses. Runs
//! on every host; the fixtures run the same forms for real on arm64.

use super::decode::{Insn, Literal, decode};
use super::emit::{Assembler, BR_SCRATCH, LINK, SCRATCH};
use super::relocate;

const PC: u64 = 0x1_0000_4000;

/// Relocates `word` from `PC` to `base`; returns the emitted words and all emitted bytes.
fn relocated(word: u32, base: u64) -> (Vec<u32>, Vec<u8>) {
    let mut asm = Assembler::new(base);
    relocate(&mut asm, decode(word, PC), PC);
    let bytes = asm.finish();
    let words = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect();
    (words, bytes)
}

/// The 64-bit value the literal load at word `index` of code placed at `base` reads.
fn literal(words: &[u32], bytes: &[u8], index: usize, base: u64) -> u64 {
    let Insn::Literal { target, .. } = decode(words[index], base + 4 * index as u64) else {
        panic!("word {index} is a literal load: {:#010x}", words[index]);
    };
    let at = usize::try_from(target - base).expect("an offset");
    u64::from_le_bytes(bytes[at..at + 8].try_into().expect("8 bytes"))
}

const NEAR: u64 = PC + 0x1000;
const FAR: u64 = PC + 0x07f0_0000;
const VERY_FAR: u64 = PC + 0x2_0000_0000;

#[test]
fn branches_keep_their_form_in_reach_and_go_through_x16_out_of_reach() {
    let (words, _) = relocated(0x1400_0002, NEAR);
    assert_eq!(
        decode(words[0], NEAR),
        Insn::Branch {
            link: false,
            target: PC + 8
        }
    );
    let (words, pool) = relocated(0x1400_0002, VERY_FAR);
    assert_eq!(
        (words[0] & 0xff00_001f, words[1]),
        (0x5800_0000 | SCRATCH, BR_SCRATCH)
    );
    assert_eq!(literal(&words, &pool, 0, VERY_FAR), PC + 8);
}

#[test]
fn branch_with_link_sets_the_original_return_address() {
    for base in [NEAR, VERY_FAR] {
        let (words, pool) = relocated(0x9400_0010, base);
        assert_eq!(
            words[0] & 0xff00_001f,
            0x5800_0000 | LINK,
            "ldr x30, literal"
        );
        assert_eq!(literal(&words, &pool, 0, base), PC + 4);
        let goes_to_target = match decode(words[1], base + 4) {
            Insn::Branch {
                link: false,
                target,
            } => target == PC + 0x40,
            _ => words[2] == BR_SCRATCH && literal(&words, &pool, 1, base) == PC + 0x40,
        };
        assert!(goes_to_target, "{base:#x}: {words:x?}");
    }
}

#[test]
fn call_through_register_sets_the_original_return_address() {
    let (words, pool) = relocated(0xd63f_0020, FAR);
    assert_eq!(words[0], 0xaa01_03f0, "mov x16, x1");
    assert_eq!(literal(&words, &pool, 1, FAR), PC + 4);
    assert_eq!(words[2], BR_SCRATCH);
}

#[test]
fn conditional_branches_invert_around_an_absolute_jump_out_of_reach() {
    // b.eq, cbz x0, tbnz x0 #3: near they keep their form, far they skip an absolute jump.
    for (word, target, inverted) in [
        (0x5400_0080, PC + 16, 0x5400_0061),
        (0xb400_0040, PC + 8, 0xb500_0060),
        (0x3718_0060, PC + 12, 0x3618_0060),
    ] {
        let (words, _) = relocated(word, PC + 0x100);
        assert_eq!(
            decode(words[0], PC + 0x100).reference(),
            Some(target),
            "{word:#x} near"
        );
        let (words, pool) = relocated(word, FAR);
        assert_eq!(
            words[0], inverted,
            "{word:#x} skips the jump when the condition fails"
        );
        assert_eq!(
            (literal(&words, &pool, 1, FAR), words[2]),
            (target, BR_SCRATCH)
        );
    }
    // b.al always branches: no inverse, just the jump.
    let (words, pool) = relocated(0x5400_008e, VERY_FAR);
    assert_eq!(
        (literal(&words, &pool, 0, VERY_FAR), words[1]),
        (PC + 16, BR_SCRATCH)
    );
}

#[test]
fn addresses_are_recomputed_or_loaded() {
    let (words, _) = relocated(0x1000_0081, PC + 0x100);
    assert_eq!(
        decode(words[0], PC + 0x100),
        Insn::Adr {
            rd: 1,
            target: PC + 16
        }
    );
    let (words, pool) = relocated(0x1000_0081, FAR);
    assert_eq!(
        (words[0] & 0xff00_001f, literal(&words, &pool, 0, FAR)),
        (0x5800_0001, PC + 16)
    );
    let (words, _) = relocated(0xb000_0001, FAR);
    assert_eq!(
        decode(words[0], FAR),
        Insn::Adrp {
            rd: 1,
            target: PC + 0x1000
        }
    );
    let (words, pool) = relocated(0xb000_0001, VERY_FAR);
    assert_eq!(literal(&words, &pool, 0, VERY_FAR), PC + 0x1000);
}

#[test]
fn literal_loads_read_through_x16_out_of_reach() {
    // The last column is what an assembler gives for the same load from [x16].
    for (word, kind, far) in [
        (0x1800_0041, Literal::W, 0xb940_0201),
        (0x5800_0041, Literal::X, 0xf940_0201),
        (0x9800_0041, Literal::SignedW, 0xb980_0201),
        (0xd800_0040, Literal::Prefetch, 0xf980_0200),
        (0x1c00_0041, Literal::S, 0xbd40_0201),
        (0x5c00_0041, Literal::D, 0xfd40_0201),
        (0x9c00_0041, Literal::Q, 0x3dc0_0201),
    ] {
        let (words, _) = relocated(word, PC + 0x100);
        assert_eq!(
            decode(words[0], PC + 0x100).reference(),
            Some(PC + 8),
            "{kind:?} near"
        );
        let (words, pool) = relocated(word, FAR);
        assert_eq!(literal(&words, &pool, 0, FAR), PC + 8, "{kind:?} address");
        assert_eq!(words[1], far, "{kind:?} load");
    }
}
