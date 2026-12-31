//! Instruction words with the text a disassembler gives for them.

use super::{Branch, Stub, Use, scan, stub, usage};

const START: u64 = 0x10_0000;
const PAGE: u64 = START + 0x1000;

const ADRP_X8: u32 = 0xb000_0008; // adrp x8, one page after this one
const ADD_X8_16: u32 = 0x9100_4108; // add x8, x8, #16
const LDR_X9_X8_8: u32 = 0xf940_0509; // ldr x9, [x8, #8]
const MOV_X9_X8: u32 = 0xaa08_03e9; // mov x9, x8
const BLR_X9: u32 = 0xd63f_0120; // blr x9
const NOP: u32 = 0xd503_201f;
const RET: u32 = 0xd65f_03c0;

fn code(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_le_bytes()).collect()
}

/// This piece, and one function after it. All else is data.
fn is_code(address: u64) -> bool {
    (START..PAGE).contains(&address) || address == PAGE + 16
}

/// The number of the instruction and the address it uses.
fn found(words: &[u32]) -> Vec<(u64, u64)> {
    let mut found = Vec::new();
    scan(&code(words), START, &is_code, &mut |source, target| {
        found.push(((source - START) / 4, target))
    });
    found
}

#[test]
fn completes_a_page_address() {
    assert_eq!(
        found(&[ADRP_X8, 0xd942_0108]),
        [(1, PAGE + 32)],
        "ldapur x8, [x8, #0x20]"
    );
    assert_eq!(found(&[ADRP_X8, 0xc89f_fd00]), [(1, PAGE)], "stlr x0, [x8]");
    assert_eq!(found(&[ADRP_X8, NOP, ADD_X8_16]), [(2, PAGE + 16)]);
    assert_eq!(found(&[ADRP_X8, LDR_X9_X8_8]), [(1, PAGE + 8)]);
    assert_eq!(
        found(&[ADRP_X8, 0xf900_0900]),
        [(1, PAGE + 16)],
        "str x0, [x8, #16]"
    );
    assert_eq!(
        found(&[ADRP_X8, 0xa941_0500]),
        [(1, PAGE + 16)],
        "ldp x0, x1, [x8, #16]"
    );
    assert_eq!(
        found(&[ADRP_X8, 0x3dc0_0500]),
        [(1, PAGE + 16)],
        "ldr q0, [x8, #16]"
    );
    assert_eq!(
        found(&[ADRP_X8, 0xf85f_8100]),
        [(1, PAGE - 8)],
        "ldur x0, [x8, #-8]"
    );
    assert_eq!(
        found(&[ADRP_X8, 0xf821_0100]),
        [(1, PAGE)],
        "ldadd x1, x0, [x8]"
    );
    assert_eq!(
        found(&[ADRP_X8, 0x9140_0508]),
        [(1, PAGE + 0x1000)],
        "add x8, x8, #1, lsl #12"
    );
}

#[test]
fn reads_addresses_near_the_instruction() {
    assert_eq!(found(&[0x1000_0080]), [(0, START + 16)], "adr x0, #16");
    assert_eq!(found(&[0x5800_0080]), [(0, START + 16)], "ldr x0, #16");
}

#[test]
fn follows_register_moves_into_calls() {
    let calls = [ADRP_X8, ADD_X8_16, MOV_X9_X8, BLR_X9];
    assert_eq!(found(&calls), [(1, PAGE + 16), (3, PAGE + 16)]);
    // Through a slot: the load and the call both name the slot.
    assert_eq!(
        found(&[ADRP_X8, LDR_X9_X8_8, BLR_X9]),
        [(1, PAGE + 8), (2, PAGE + 8)]
    );
}

#[test]
fn forgets_an_overwritten_register() {
    let overwrites = [
        (0xd280_0028, "movz x8, #1"),
        (0xf940_0008, "ldr x8, [x0]"),
        (0xa940_2000, "ldp x0, x8, [x0]"),
        (0x8b01_0008, "add x8, x0, x1"),
        (0x9e66_0008, "fmov x8, d0"),
        (0x4e08_3c08, "mov x8, v0.d[0]"),
        (0xf840_8500, "ldr x0, [x8], #8"),
        (0xd53b_d048, "mrs x8, tpidr_el0"),
        (0xc85f_7c08, "ldxr x8, [x0]"),
        (0xc87f_2000, "ldxp x0, x8, [x0]"),
        (0xc808_7c01, "stxr w8, x1, [x0]"),
        (0xc8df_fc08, "ldar x8, [x0]"),
        (0xc8a8_7c01, "cas x8, x1, [x0]"),
        (0x4828_7c02, "casp x8, x9, x2, x3, [x0]"),
        (0xd942_0008, "ldapur x8, [x0, #0x20]"),
        (0x9400_0040, "bl"),
        (0xd63f_0020, "blr x1"),
        (0xd61f_0020, "br x1"),
        (RET, "ret"),
        (0x0000_0000, "udf #0"),
    ];
    for (word, text) in overwrites {
        let last = found(&[ADRP_X8, word, ADD_X8_16]);
        assert!(
            last.iter().all(|(index, _)| *index != 2),
            "{text}: {last:?}"
        );
    }
}

#[test]
fn keeps_a_register_that_is_not_written() {
    let harmless = [
        (0xf900_0008, "str x8, [x0]"),
        (0x1e61_2808, "fadd d8, d0, d1"),
        (0x4e01_0288, "tbl v8.16b, { v20.16b }, v1.16b"),
        (0x3dc0_0008, "ldr q8, [x0]"),
        (0xfa40_0828, "ccmp x1, #0, #8, eq"),
        (0xf980_0008, "prfm #8, [x0]"),
        (0xc89f_fc08, "stlr x8, [x0]"),
        (0xc89f_fd01, "stlr x1, [x8]"),
        (0xb400_0040, "cbz x0, #8"),
    ];
    for (word, text) in harmless {
        // The branch arrives after the last instruction, so nothing is forgotten before it.
        assert_eq!(
            found(&[ADRP_X8, word, ADD_X8_16, NOP]).last(),
            Some(&(2, PAGE + 16)),
            "{text}"
        )
    }
}

#[test]
fn a_called_function_keeps_the_saved_registers() {
    // adrp x19; bl; add x19, x19, #16
    assert_eq!(
        found(&[0xb000_0013, 0x9400_0040, 0x9100_4273]).last(),
        Some(&(2, PAGE + 16))
    );
}

#[test]
fn forgets_everything_where_a_branch_arrives() {
    // cbz x0, #8 arrives at the ADD, which another path may reach with another x8.
    assert_eq!(found(&[0xb400_0060, ADRP_X8, NOP, ADD_X8_16]), []);
}

#[test]
fn reports_branches_that_leave_the_piece() {
    // b #8 inside, b #0x100 outside, bl #-4 inside but a call.
    assert_eq!(
        found(&[0x1400_0002, 0x1400_0040, 0x97ff_ffff]),
        [(1, START + 0x104), (2, START + 4)]
    );
}

#[test]
fn tells_reads_from_writes() {
    let cases = [
        (LDR_X9_X8_8, Use::Load),
        (0xf900_0900, Use::Write),
        (0xa941_0500, Use::Load),  // ldp x0, x1, [x8, #16]
        (0xa901_0500, Use::Write), // stp x0, x1, [x8, #16]
        (0x3dc0_0500, Use::Read),  // ldr q0, [x8, #16]
        (0x3d80_0500, Use::Write), // str q0, [x8, #16]
        (0xf821_0100, Use::Write), // ldadd x1, x0, [x8]
        (0xf8bf_c100, Use::Load),  // ldapr x0, [x8]
        (0xc8df_fd00, Use::Load),  // ldar x0, [x8]
        (0xc89f_fd00, Use::Write), // stlr x0, [x8]
        (0xd942_0108, Use::Load),  // ldapur x8, [x8, #0x20]
        (0x1903_0109, Use::Write), // stlurb w9, [x8, #0x30]
        (ADD_X8_16, Use::Address),
        (0x9400_0001, Use::Direct(Branch::Call)),
        (0x1400_0001, Use::Direct(Branch::Jump)),
        (BLR_X9, Use::Through(Branch::Call)),
        (0xd61f_0200, Use::Through(Branch::Jump)), // br x16
    ];
    for (word, expected) in cases {
        assert_eq!(usage(word), Some(expected), "{word:#x}");
    }
    assert_eq!(usage(RET), None);
}

#[test]
fn recognizes_what_a_linker_puts_between_caller_and_function() {
    // adrp x16; ldr x16, [x16, #8]; br x16
    let through_slot = code(&[0xb000_0010, 0xf940_0610, 0xd61f_0200]);
    assert_eq!(
        stub(&through_slot, START, &is_code),
        Some(Stub::Slot(PAGE + 8))
    );
    assert_eq!(stub(&through_slot[4..], START, &is_code), None);
    // adrp x16; add x16, x16, #16; br x16
    let far = code(&[0xb000_0010, 0x9100_4210, 0xd61f_0200]);
    assert_eq!(stub(&far, START, &is_code), Some(Stub::Code(PAGE + 16)));
    assert_eq!(
        stub(&code(&[0xb000_0010, 0xf940_0610, NOP]), START, &is_code),
        None
    );
}

#[test]
fn only_a_whole_pointer_in_a_general_register_is_a_load() {
    let cases = [
        (0xf940_0509, Use::Load, "ldr x9, [x8, #8]"),
        (0xf840_8109, Use::Load, "ldur x9, [x8, #8]"),
        (0xf840_8909, Use::Load, "ldtr x9, [x8, #8]"),
        (0xf840_8509, Use::Load, "ldr x9, [x8], #8"),
        (0xf840_8d09, Use::Load, "ldr x9, [x8, #8]!"),
        (0xd940_8109, Use::Load, "ldapur x9, [x8, #8]"),
        (0xf8bf_c109, Use::Load, "ldapr x9, [x8]"),
        (0xc8df_fd09, Use::Load, "ldar x9, [x8]"),
        (0xc8df_7d09, Use::Load, "ldlar x9, [x8]"),
        (0xc85f_7d09, Use::Load, "ldxr x9, [x8]"),
        (0xc85f_fd09, Use::Load, "ldaxr x9, [x8]"),
        (0xc87f_2909, Use::Load, "ldxp x9, x10, [x8]"),
        (0xa940_2909, Use::Load, "ldp x9, x10, [x8]"),
        (0xa840_2909, Use::Load, "ldnp x9, x10, [x8]"),
        (0xa8c1_2909, Use::Load, "ldp x9, x10, [x8], #16"),
        (0xa9c1_2909, Use::Load, "ldp x9, x10, [x8, #16]!"),
        (0x5800_0049, Use::Load, "ldr x9, #8"),
        (0xf940_051f, Use::Read, "ldr xzr, [x8, #8]"),
        (0xa940_291f, Use::Read, "ldp xzr, x10, [x8]"),
        (0xb940_0509, Use::Read, "ldr w9, [x8, #4]"),
        (0xb980_0509, Use::Read, "ldrsw x9, [x8, #4]"),
        (0x7940_0509, Use::Read, "ldrh w9, [x8, #2]"),
        (0x7980_0509, Use::Read, "ldrsh x9, [x8, #2]"),
        (0x3940_0509, Use::Read, "ldrb w9, [x8, #1]"),
        (0x3980_0509, Use::Read, "ldrsb x9, [x8, #1]"),
        (0xb840_8109, Use::Read, "ldur w9, [x8, #8]"),
        (0xb880_8109, Use::Read, "ldursw x9, [x8, #8]"),
        (0x9940_8109, Use::Read, "ldapur w9, [x8, #8]"),
        (0x9980_8109, Use::Read, "ldapursw x9, [x8, #8]"),
        (0xb8bf_c109, Use::Read, "ldapr w9, [x8]"),
        (0x88df_fd09, Use::Read, "ldar w9, [x8]"),
        (0x885f_7d09, Use::Read, "ldxr w9, [x8]"),
        (0x887f_2909, Use::Read, "ldxp w9, w10, [x8]"),
        (0x2940_2909, Use::Read, "ldp w9, w10, [x8]"),
        (0x6940_2909, Use::Read, "ldpsw x9, x10, [x8]"),
        (0x1800_0049, Use::Read, "ldr w9, #8"),
        (0x9800_0049, Use::Read, "ldrsw x9, #8"),
        (0xfd40_0509, Use::Read, "ldr d9, [x8, #8]"),
        (0x3dc0_0509, Use::Read, "ldr q9, [x8, #16]"),
        (0xfc40_8109, Use::Read, "ldur d9, [x8, #8]"),
        (0x6d40_2909, Use::Read, "ldp d9, d10, [x8]"),
        (0xad40_2909, Use::Read, "ldp q9, q10, [x8]"),
        (0x5c00_0049, Use::Read, "ldr d9, #8"),
        (0x4c40_7d09, Use::Read, "ld1 { v9.2d }, [x8]"),
        (0xf980_0500, Use::Read, "prfm pldl1keep, [x8, #8]"),
        (0xd800_0040, Use::Read, "prfm pldl1keep, #8"),
        (0xf900_0509, Use::Write, "str x9, [x8, #8]"),
        (0xf820_8109, Use::Write, "swp x0, x9, [x8]"),
        (0xf8a0_0109, Use::Write, "ldadda x0, x9, [x8]"),
        (0xc8a0_7d09, Use::Write, "cas x0, x9, [x8]"),
        (0xc8e0_fd09, Use::Write, "casal x0, x9, [x8]"),
        (0x4860_fd0a, Use::Write, "caspal x0, x1, x10, x11, [x8]"),
        (0xc80a_7d09, Use::Write, "stxr w10, x9, [x8]"),
    ];
    for (word, expected, text) in cases {
        assert_eq!(usage(word), Some(expected), "{text}");
    }
}

#[test]
fn a_call_needs_the_whole_pointer() {
    assert_eq!(
        found(&[ADRP_X8, 0xb940_0509, BLR_X9]),
        [(1, PAGE + 4)],
        "ldr w9, [x8, #4]"
    );
    assert_eq!(
        found(&[ADRP_X8, 0x6940_2909, BLR_X9]),
        [(1, PAGE)],
        "ldpsw x9, x10, [x8]"
    );
    // ldp x10, x9, [x8]: the second register comes from the next slot.
    assert_eq!(
        found(&[ADRP_X8, 0xa940_250a, BLR_X9]),
        [(1, PAGE), (2, PAGE + 8)]
    );
}

#[test]
fn a_register_leads_only_to_code_or_through_a_slot() {
    // add x9, x8, #32 gives the address of data, which cannot be called.
    assert_eq!(found(&[ADRP_X8, 0x9100_8109, BLR_X9]), [(1, PAGE + 32)]);
    // ldr x9, #8 loads what is stored in the code, which is no slot.
    assert_eq!(found(&[0x5800_0049, BLR_X9]), [(0, START + 8)]);
    // adrp x16; add x16, x16, #32; br x16
    let to_data = code(&[0xb000_0010, 0x9100_8210, 0xd61f_0200]);
    assert_eq!(stub(&to_data, START, &is_code), None);
}
