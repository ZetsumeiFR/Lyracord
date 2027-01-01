//! Loads and stores.

use super::super::{field, is, register, signed};
use super::{STACK, all, at, general, made, of, vector, with_stack};
use crate::code::Register;
use crate::code::flow::{Base, Flow, Meaning, Registers, Touch};

/// How a load or store forms its address.
struct Form {
    distance: Option<u64>,
    /// What is added to the base.
    moved: Option<u64>,
    /// A register that is added.
    index: Option<Register>,
}

/// What a load or store does with which registers.
struct Transfer {
    /// To memory.
    from: Registers,
    /// From memory.
    to: Registers,
    size: u32,
    is_read: bool,
    is_written: bool,
    meaning: Meaning,
}

pub(super) fn load_or_store(word: u32) -> Option<Flow> {
    if is(word, 0x3b00_0000, 0x1800_0000) {
        return literal(word);
    }
    let constant = |distance: i64| Form {
        distance: Some(distance.cast_unsigned()),
        moved: None,
        index: None,
    };
    let moving = |distance: i64, is_before: bool| Form {
        distance: Some(if is_before { distance } else { 0 }.cast_unsigned()),
        moved: Some(distance.cast_unsigned()),
        index: None,
    };
    let near = signed(word, 12, 9);
    let (form, transfer) = if is(word, 0x3a00_0000, 0x2800_0000) {
        let transfer = pair(word)?;
        let distance = signed(word, 15, 7) * i64::from(transfer.size / 2);
        let form = match word >> 23 & 3 {
            0 | 2 => constant(distance),
            mode => moving(distance, mode == 3),
        };
        (form, transfer)
    } else if is(word, 0x3b00_0000, 0x3900_0000) {
        let transfer = single(word)?;
        let distance = i64::from(word >> 10 & 0xfff) * i64::from(transfer.size.max(1));
        (constant(distance), transfer)
    } else if is(word, 0x3b20_0000, 0x3800_0000) {
        let form = match word >> 10 & 3 {
            0 | 2 => constant(near),
            mode => moving(near, mode == 3),
        };
        (form, single(word)?)
    } else if is(word, 0x3b20_0c00, 0x3820_0800) {
        let form = Form {
            distance: None,
            moved: None,
            index: register(word, 16),
        };
        (form, single(word)?)
    } else if is(word, 0x3f20_0c00, 0x3820_0000) {
        (constant(0), atomic(word)?)
    } else if is(word, 0x3f00_0000, 0x0800_0000) {
        (constant(0), exclusive(word)?)
    } else if is(word, 0x3f20_0c00, 0x1900_0000) {
        (constant(near), single(word)?)
    } else if is(word, 0xbe00_0000, 0x0c00_0000) {
        return vectors(word);
    } else {
        return None;
    };
    let base = at(word, 5);
    let mut flow = made(
        all([with_stack(word, 5), transfer.from]).with(form.index),
        transfer.to,
    );
    if transfer.is_read || transfer.is_written {
        flow.touches[0] = Some(Touch {
            base: Base::Register(base),
            index: form.index,
            distance: form.distance,
            size: transfer.size,
            is_read: transfer.is_read,
            is_written: transfer.is_written,
        });
    }
    flow.data = transfer.from;
    flow.meaning = transfer.meaning;
    flow.moved = form.moved.map(|distance| (base, distance));
    Some(flow)
}

/// A load of something between the functions. PRFM only announces one.
fn literal(word: u32) -> Option<Flow> {
    let size = match (word >> 26 & 1, word >> 30) {
        (0, 3) => return Some(Flow::NOTHING),
        (0, 1) | (1, 1) => 8,
        (0, _) | (1, 0) => 4,
        (1, 2) => 16,
        _ => return None,
    };
    let is_vector = word >> 26 & 1 == 1;
    let to = if is_vector {
        vector(field(word, 0))
    } else {
        of(word, 0)
    };
    let mut flow = made(Registers::default(), to);
    flow.touches[0] = Some(Touch {
        base: Base::Fixed(0),
        index: None,
        distance: None,
        size,
        is_read: true,
        is_written: false,
    });
    Some(flow)
}

fn moves(from: Registers, to: Registers, size: u32, is_store: bool) -> Transfer {
    Transfer {
        from: if is_store { from } else { Registers::default() },
        to: if is_store { Registers::default() } else { to },
        size,
        is_read: !is_store,
        is_written: is_store,
        meaning: Meaning::Other,
    }
}

/// The registers of whole loads and stores. Zero is stored as a number.
fn whole(registers: [Option<u8>; 2], is_store: bool) -> Meaning {
    let registers = registers.map(|number| number.filter(|number| *number != STACK).map(Register));
    if is_store {
        Meaning::Store(registers)
    } else {
        Meaning::Load(registers)
    }
}

fn single(word: u32) -> Option<Transfer> {
    let (size, kind) = (word >> 30, word >> 22 & 3);
    let value = field(word, 0);
    if word >> 26 & 1 == 1 {
        let (size, is_store) = match (size, kind) {
            (size, 0 | 1) => (1 << size, kind == 0),
            (0, 2 | 3) => (16, kind == 2),
            _ => return None,
        };
        return Some(moves(vector(value), vector(value), size, is_store));
    }
    let is_store = kind == 0;
    match (size, kind) {
        // PRFM.
        (3, 2) => Some(Transfer {
            is_read: false,
            ..moves(Registers::default(), Registers::default(), 0, false)
        }),
        (2 | 3, 3) => None,
        _ => Some(Transfer {
            meaning: if size == 3 {
                whole([Some(value), None], is_store)
            } else {
                Meaning::Other
            },
            ..moves(general(value), general(value), 1 << size, is_store)
        }),
    }
}

fn pair(word: u32) -> Option<Transfer> {
    let values = [field(word, 0), field(word, 10)];
    let is_store = word >> 22 & 1 == 0;
    if word >> 26 & 1 == 1 {
        let each = match word >> 30 {
            3 => return None,
            size => 4 << size,
        };
        let both = all(values.map(vector));
        return Some(moves(both, both, each * 2, is_store));
    }
    let both = all(values.map(general));
    match (word >> 30, is_store) {
        (0, _) | (1, false) => Some(moves(both, both, 8, is_store)),
        (2, _) => Some(Transfer {
            meaning: whole(values.map(Some), is_store),
            ..moves(both, both, 16, is_store)
        }),
        _ => None,
    }
}

/// LDADD and its kind, SWP and LDAPR.
fn atomic(word: u32) -> Option<Transfer> {
    let size = 1 << (word >> 30);
    let (source, to) = (of(word, 16), of(word, 0));
    match word >> 12 & 15 {
        0..=8 => Some(Transfer {
            from: source,
            to,
            size,
            is_read: true,
            is_written: true,
            meaning: Meaning::Other,
        }),
        12 if is(word, 0x00df_0000, 0x009f_0000) => Some(Transfer {
            meaning: if size == 8 {
                whole([Some(field(word, 0)), None], false)
            } else {
                Meaning::Other
            },
            ..moves(to, to, size, false)
        }),
        _ => None,
    }
}

/// Those for one processor at a time, those in order, and CAS.
fn exclusive(word: u32) -> Option<Transfer> {
    let size = 1 << (word >> 30);
    let (value, second, status) = (of(word, 0), of(word, 10), of(word, 16));
    let is_load = word >> 22 & 1 == 1;
    let is_compared = |values, expected, size| Transfer {
        from: all([values, expected]),
        to: expected,
        size,
        is_read: true,
        is_written: true,
        meaning: Meaning::Other,
    };
    Some(match (word >> 23 & 1, word >> 21 & 1) {
        (0, 0) if is_load => moves(value, value, size, false),
        // It also says whether it has stored.
        (0, 0) => Transfer {
            to: status,
            ..moves(value, value, size, true)
        },
        (0, 1) if word >> 31 == 1 => {
            let both = all([value, second]);
            let transfer = moves(both, both, size * 2, !is_load);
            Transfer {
                to: if is_load { both } else { status },
                ..transfer
            }
        }
        (0, 1) => {
            // CASP: two registers that follow each other.
            let two = |place| all([of(word, place), general(field(word, place) | 1)]);
            is_compared(two(0), two(16), 8 << (word >> 30 & 1))
        }
        (1, 0) => moves(value, value, size, !is_load),
        _ => is_compared(value, status, size),
    })
}

/// LD1 to LD4 and ST1 to ST4: up to four vectors, or a part of each.
fn vectors(word: u32) -> Option<Flow> {
    let is_part = word >> 24 & 1 == 1;
    let count = if is_part {
        (word >> 12 & 2 | word >> 21 & 1) + 1
    } else {
        match word >> 12 & 15 {
            0 | 2 => 4,
            4 | 6 => 3,
            8 | 10 => 2,
            7 => 1,
            _ => return None,
        }
    };
    let list = (0..4_u8)
        .filter(|more| u32::from(*more) < count)
        .fold(Registers::default(), |list, more| {
            all([list, vector(field(word, 0) + more)])
        });
    let is_store = word >> 22 & 1 == 0;
    let mut flow = made(
        // A part leaves the rest of the vector as it was.
        all([
            with_stack(word, 5),
            if is_store || is_part {
                list
            } else {
                Registers::default()
            },
        ]),
        if is_store { Registers::default() } else { list },
    );
    flow.touches[0] = Some(Touch {
        base: Base::Register(at(word, 5)),
        index: None,
        distance: Some(0),
        size: 16 * count,
        is_read: !is_store,
        is_written: is_store,
    });
    flow.data = if is_store || is_part {
        list
    } else {
        Registers::default()
    };
    if word >> 23 & 1 == 1 {
        let base = at(word, 5);
        let whole = if word >> 30 & 1 == 1 { 16 } else { 8 };
        if field(word, 16) == STACK && !is_part {
            // The base moves by what was used.
            flow.moved = Some((base, u64::from(whole * count)));
        } else {
            // By a register, or by the size of the parts: not followed, but still made from what it was.
            flow.read = all([flow.read, of(word, 16)]);
            flow.data = all([flow.data, of(word, 16)]);
            flow.written = all([flow.written, with_stack(word, 5)]);
            flow.partly = with_stack(word, 5);
        }
    }
    Some(flow)
}
