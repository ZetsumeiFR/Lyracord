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
    assert_eq!(changed(0xfa51_9822), nothing, "ccmp x1, #0x11, #2, ls");
    assert_eq!(changed(0xd940_8268), [8], "ldapur x8, [x19, #8]");
    assert_eq!(changed(0xd900_8268), nothing, "stlur x8, [x19, #8]");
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
