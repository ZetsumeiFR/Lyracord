//! [`Flow`] of an instruction for arm64, by the groups in which the processor's manual lists them.

mod memory;
mod vectors;

use memory::load_or_store;
use vectors::with_vectors;

use super::{field, is};
use crate::code::Register;
use crate::code::flow::{Flow, Meaning, Registers, VECTORS};

/// As the base of an address, and where a constant is added, 31 is the stack pointer. Elsewhere it is zero.
const STACK: u8 = 31;

pub(super) fn flow(word: u32, address: u64) -> Option<Flow> {
    match word >> 25 & 15 {
        0b1000 | 0b1001 => with_constant(word, address),
        0b1010 | 0b1011 => branch(word),
        0b0100 | 0b0110 | 0b1100 | 0b1110 => load_or_store(word),
        0b0101 | 0b1101 => with_registers(word),
        0b0111 | 0b1111 => with_vectors(word),
        // UDF, which ends the program. The rest is for registers of other lengths.
        _ => is(word, 0xffff_0000, 0).then_some(Flow::NOTHING),
    }
}

fn at(word: u32, place: u32) -> Register {
    Register(field(word, place))
}

/// A general register. Zero has no content.
fn general(number: u8) -> Registers {
    Registers::default().with((number != STACK).then_some(Register(number)))
}

fn of(word: u32, place: u32) -> Registers {
    general(field(word, place))
}

fn vector(number: u8) -> Registers {
    Registers::default().with(Some(Register(VECTORS + number % 32)))
}

fn with_stack(word: u32, place: u32) -> Registers {
    Registers::default().with(Some(at(word, place)))
}

fn all<const COUNT: usize>(sets: [Registers; COUNT]) -> Registers {
    Registers(sets.iter().fold(0, |all, set| all | set.0))
}

fn made(read: Registers, written: Registers) -> Flow {
    Flow {
        read,
        written,
        data: read,
        ..Flow::NOTHING
    }
}

fn with_constant(word: u32, address: u64) -> Option<Flow> {
    let (to, from) = (of(word, 0), of(word, 5));
    let sets_flags = word >> 29 & 3;
    let is_whole = word >> 31 == 1;
    Some(match word >> 23 & 7 {
        0 | 1 => {
            let number = if is_whole {
                super::page(word, address)
            } else {
                address.wrapping_add_signed(super::distance(word))
            };
            let meaning = match super::register(word, 0) {
                Some(to) => Meaning::Number { to, number },
                None => Meaning::Other,
            };
            Flow {
                meaning,
                ..made(Registers::default(), to)
            }
        }
        2 => {
            let only_flags = word >> 29 & 1 == 1;
            let to = if only_flags { to } else { with_stack(word, 0) };
            let distance = super::amount(word);
            let meaning = Meaning::Add {
                to: at(word, 0),
                from: at(word, 5),
                distance: if word >> 30 & 1 == 1 {
                    distance.wrapping_neg()
                } else {
                    distance
                },
            };
            // With flags 31 is no register that gets the sum.
            let is_exact = is_whole && !(only_flags && field(word, 0) == STACK);
            Flow {
                meaning: if is_exact { meaning } else { Meaning::Other },
                ..made(with_stack(word, 5), to)
            }
        }
        4 if sets_flags == 3 => made(from, to),
        4 => made(from, with_stack(word, 0)),
        5 => match sets_flags {
            0 => made(Registers::default(), to),
            2 => {
                let number = u64::from(word >> 5 & 0xffff) << ((word >> 21 & 3) * 16);
                let meaning = match super::register(word, 0) {
                    Some(to) => Meaning::Number { to, number },
                    None => Meaning::Other,
                };
                Flow {
                    meaning,
                    ..made(Registers::default(), to)
                }
            }
            3 => made(to, to),
            _ => return None,
        },
        6 if sets_flags == 1 => made(all([from, to]), to),
        6 => made(from, to),
        7 => made(all([from, of(word, 16)]), to),
        _ => return None,
    })
}

fn branch(word: u32) -> Option<Flow> {
    let value = of(word, 0);
    if is(word, 0x7c00_0000, 0x1400_0000) || is(word, 0xff00_0010, 0x5400_0000) {
        Some(Flow::NOTHING)
    } else if is(word, 0x7c00_0000, 0x3400_0000) {
        Some(made(value, Registers::default()))
    } else if is(word, 0xff9f_fc1f, 0xd61f_0000) {
        // BR, BLR and RET.
        Some(made(of(word, 5), Registers::default()))
    } else if is(word, 0xffe0_001f, 0xd420_0000)
        || is(word, 0xffff_f01f, 0xd503_201f)
        || is(word, 0xffff_f01f, 0xd503_301f)
    {
        // BRK, hints and barriers.
        Some(Flow::NOTHING)
    } else if is(word, 0xfff0_0000, 0xd530_0000) {
        // MRS.
        Some(made(Registers::default(), value))
    } else if is(word, 0xfff0_0000, 0xd510_0000) {
        Some(made(value, Registers::default()))
    } else {
        None
    }
}

fn with_registers(word: u32) -> Option<Flow> {
    let (to, first, second) = (of(word, 0), of(word, 5), of(word, 16));
    let is_copy = is(word, 0xffe0_ffe0, 0xaa00_03e0) && field(word, 0) != STACK;
    Some(if is_copy && field(word, 16) != STACK {
        Flow {
            meaning: Meaning::Add {
                to: at(word, 0),
                from: at(word, 16),
                distance: 0,
            },
            ..made(second, to)
        }
    } else if is(word, 0x1f00_0000, 0x0a00_0000) || is(word, 0x1f20_0000, 0x0b00_0000) {
        made(all([first, second]), to)
    } else if is(word, 0x1fe0_0000, 0x0b20_0000) {
        // With an extended register, the stack pointer can be used and set.
        let only_flags = word >> 29 & 1 == 1;
        let to = if only_flags { to } else { with_stack(word, 0) };
        made(all([with_stack(word, 5), second]), to)
    } else if is(word, 0x1fe0_fc00, 0x1a00_0000) {
        // ADC and SBC.
        made(all([first, second]), to)
    } else if is(word, 0x3fe0_0010, 0x3a40_0000) {
        let has_number = word >> 11 & 1 == 1;
        let read = if has_number {
            first
        } else {
            all([first, second])
        };
        made(read, Registers::default())
    } else if is(word, 0x3fe0_0800, 0x1a80_0000) || is(word, 0x7fe0_0000, 0x1ac0_0000) {
        // CSEL and its kind, then those with two sources.
        made(all([first, second]), to)
    } else if is(word, 0x7fe0_0000, 0x5ac0_0000) {
        // With one source. Those that sign an address also take what was there.
        let signs = word >> 16 & 31 == 1;
        made(if signs { all([first, to]) } else { first }, to)
    } else if is(word, 0x1f00_0000, 0x1b00_0000) {
        made(all([first, second, of(word, 10)]), to)
    } else {
        return None;
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::code::flow::{Base, Touch};

    fn one(word: u32) -> Flow {
        flow(word, 0x1000).expect("is known")
    }

    #[test]
    fn what_an_instruction_reads_and_writes() {
        for (word, read, written, data) in [
            (0xaa01_03f3, &[1][..], &[19][..], &[1][..]), // mov x19, x1
            (0xf900_0109, &[8, 9], &[], &[9]),            // str x9, [x8]
            (0xa942_8002, &[0], &[0, 2], &[]),            // ldp x2, x0, [x0, #0x28]
            (0xa9be_7bfd, &[29, 30, 31], &[], &[29, 30]), // stp x29, x30, [sp, #-0x20]!
            (0xb400_0001, &[1], &[], &[1]),               // cbz x1
            (0xd61f_0020, &[1], &[], &[1]),               // br x1
            (0xf2a0_0101, &[1], &[1], &[1]),              // movk x1, #8, lsl #16
            (0x9b0a_2509, &[8, 9, 10], &[9], &[8, 9, 10]), // madd x9, x8, x10, x9
            (0xfa51_9822, &[1], &[], &[1]),               // ccmp x1, #0x11, #2, ls
            (0xf833_0008, &[0, 19], &[8], &[19]),         // ldadd x19, x8, [x0]
            (0xc8ea_fd09, &[8, 9, 10], &[10], &[9, 10]),  // casal x10, x9, [x8]
            (0xc809_fc08, &[0, 8], &[9], &[8]),           // stlxr w9, x8, [x0]
            (0x3cc0_8260, &[19], &[32], &[]),             // ldur q0, [x19, #8]
            (0x0e01_0ec8, &[22], &[40], &[22]),           // dup v8.8b, w22
            (0x9e66_0008, &[32], &[8], &[32]),            // fmov x8, d0
            (0x4ea1_1c20, &[33], &[32], &[33]),           // mov v0.16b, v1.16b
            (0x6f00_e400, &[], &[32], &[]),               // movi v0.2d, #0
            (0x8b28_63e9, &[8, 31], &[9], &[8, 31]),      // add x9, sp, x8
            (0xd503_201f, &[], &[], &[]),                 // nop
        ] {
            let flow = one(word);
            let found = [flow.read, flow.written, flow.data].map(Registers::numbers);
            assert_eq!(found, [read, written, data], "{word:#x}");
        }
    }

    #[test]
    fn where_an_instruction_touches_memory() {
        let touch = |base, distance, size, is_read, is_written| {
            Some(Touch {
                base: Base::Register(Register(base)),
                index: None,
                distance,
                size,
                is_read,
                is_written,
            })
        };
        for (word, expected) in [
            (0xb940_3a61, touch(19, Some(0x38), 4, true, false)), // ldr w1, [x19, #0x38]
            (0xa942_8002, touch(0, Some(0x28), 16, true, false)), // ldp x2, x0, [x0, #0x28]
            (0xd940_8268, touch(19, Some(8), 8, true, false)),    // ldapur x8, [x19, #8]
            (0xf833_0008, touch(0, Some(0), 8, true, true)),      // ldadd x19, x8, [x0]
            (0xf840_8509, touch(8, Some(0), 8, true, false)),     // ldr x9, [x8], #8
            (0xf800_8d09, touch(8, Some(8), 8, false, true)),     // str x9, [x8, #8]!
            (0xf900_0fe0, touch(31, Some(0x18), 8, false, true)), // str x0, [sp, #0x18]
            (0xf980_0000, None),                                  // prfm pldl1keep, [x0]
            (0x8b02_0020, None),                                  // add x0, x1, x2
        ] {
            assert_eq!(one(word).touches[0], expected, "{word:#x}");
        }
        let indexed = one(0xf861_7808).touches[0]; // ldr x8, [x0, x1, lsl #3]
        let indexed = indexed.map(|touch| (touch.index, touch.distance));
        assert_eq!(indexed, Some((Some(Register(1)), None)));
    }

    #[test]
    fn what_is_known_exactly() {
        let add = |to, from, distance: i64| Meaning::Add {
            to: Register(to),
            from: Register(from),
            distance: distance.cast_unsigned(),
        };
        for (word, expected) in [
            (0xaa01_03f3, add(19, 1, 0)),                             // mov x19, x1
            (0xd100_83ff, add(31, 31, -0x20)),                        // sub sp, sp, #0x20
            (0x9100_03fd, add(29, 31, 0)),                            // mov x29, sp
            (0x1100_0400, Meaning::Other),                            // add w0, w0, #1
            (0xf100_0400, add(0, 0, -1)),                             // subs x0, x0, #1
            (0xf100_001f, Meaning::Other),                            // cmp x0, #0
            (0xf940_0c08, Meaning::Load([Some(Register(8)), None])),  // ldr x8, [x0, #0x18]
            (0xa901_7fe0, Meaning::Store([Some(Register(0)), None])), // stp x0, xzr, [sp, #0x10]
        ] {
            assert_eq!(one(word).meaning, expected, "{word:#x}");
        }
        assert_eq!(
            one(0xf840_8509).moved,
            Some((Register(8), 8)),
            "ldr x9, [x8], #8"
        );
        let moved = one(0x4cdf_7841).moved; // ld1 {v1.4s}, [x2], #16
        assert_eq!(moved, Some((Register(2), 16)));
        let by_register = one(0x4cc3_7841); // ld1 {v1.4s}, [x2], x3
        assert_eq!(by_register.moved, None);
        assert_eq!(by_register.partly.numbers(), [2]);
        assert_eq!(by_register.data.numbers(), [3]);
        for word in [0x04bf_5029, 0xd400_0001, 0xd508_7420] {
            assert_eq!(flow(word, 0x1000), None, "{word:#x}"); // rdvl, svc, dc zva
        }
    }
}
