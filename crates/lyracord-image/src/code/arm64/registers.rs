//! What is known about the registers, and what each instruction does to them.

use super::word::{field, is, signed};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Value {
    Unknown,
    Address(u64),
    /// What the slot at this address holds.
    LoadedFrom(u64),
}

/// The general registers; number 31 is the stack pointer or zero and never tracked.
pub(super) struct Registers([Value; 31]);

impl Registers {
    pub(super) const UNKNOWN: Self = Self([Value::Unknown; 31]);

    pub(super) fn get(&self, register: u32) -> Value {
        self.0
            .get(register as usize)
            .copied()
            .unwrap_or(Value::Unknown)
    }

    fn address(&self, register: u32) -> Option<u64> {
        match self.get(register) {
            Value::Address(address) => Some(address),
            Value::Unknown | Value::LoadedFrom(_) => None,
        }
    }

    fn set(&mut self, register: u32, value: Value) {
        if let Some(slot) = self.0.get_mut(register as usize) {
            *slot = value;
        }
    }

    fn forget(&mut self, register: u32) {
        self.set(register, Value::Unknown);
    }

    /// A called function may change x0 to x18 and the return address.
    pub(super) fn forget_after_call(&mut self) {
        self.0[..=18].fill(Value::Unknown);
        self.forget(30);
    }
}

/// Applies one instruction that is not a named branch, and returns the address it uses.
pub(super) fn step(registers: &mut Registers, word: u32, address: u64) -> Option<u64> {
    match field(word, 25, 4) {
        0b1000 | 0b1001 => immediate(registers, word, address),
        0b1010 | 0b1011 => {
            system(registers, word);
            None
        }
        0b0100 | 0b0110 | 0b1100 | 0b1110 => memory(registers, word, address),
        0b0101 | 0b1101 => {
            let destination = field(word, 0, 5);
            if is(word, 0xffe0_ffe0, 0xaa00_03e0) {
                registers.set(destination, registers.get(field(word, 16, 5)));
            } else if !is(word, 0x1fe0_0000, 0x1a40_0000) {
                // Everything but a conditional comparison has a destination.
                registers.forget(destination);
            }
            None
        }
        0b0111 | 0b1111 => {
            // Vector and floating-point instructions, of which a few write a general register.
            let converts = is(word, 0x1f20_0000, 0x1e00_0000) || is(word, 0x1f20_fc00, 0x1e20_0000);
            if converts || is(word, 0xbfe0_ec00, 0x0e00_2c00) {
                registers.forget(field(word, 0, 5));
            }
            None
        }
        _ => {
            *registers = Registers::UNKNOWN;
            None
        }
    }
}

fn immediate(registers: &mut Registers, word: u32, address: u64) -> Option<u64> {
    let destination = field(word, 0, 5);
    if is(word, 0x1f00_0000, 0x1000_0000) {
        let distance = signed(word, 5, 19) << 2 | i64::from(field(word, 29, 2));
        if word >> 31 == 1 {
            let page = (address & !0xfff).wrapping_add_signed(distance << 12);
            registers.set(destination, Value::Address(page));
            return None;
        }
        let target = address.wrapping_add_signed(distance);
        registers.set(destination, Value::Address(target));
        return Some(target);
    }
    let sum = if is(word, 0xff80_0000, 0x9100_0000) {
        let shift = field(word, 22, 1) * 12;
        let amount = u64::from(field(word, 10, 12) << shift);
        registers
            .address(field(word, 5, 5))
            .map(|base| base.wrapping_add(amount))
    } else {
        None
    };
    registers.set(destination, sum.map_or(Value::Unknown, Value::Address));
    sum
}

/// What branches through a register, exceptions and system instructions leave behind.
fn system(registers: &mut Registers, word: u32) {
    if is(word, 0xfe00_0000, 0xd600_0000) && field(word, 21, 3) == 1 {
        registers.forget_after_call();
    } else if is(word, 0xffc0_0000, 0xd500_0000) {
        if field(word, 21, 1) == 1 {
            registers.forget(field(word, 0, 5));
        }
    } else {
        *registers = Registers::UNKNOWN;
    }
}

/// Loads and stores.
fn memory(registers: &mut Registers, word: u32, address: u64) -> Option<u64> {
    let (first, base, second) = (field(word, 0, 5), field(word, 5, 5), field(word, 10, 5));
    let vector = field(word, 26, 1) == 1;
    let size = field(word, 30, 2);
    let known = registers.address(base);
    if is(word, 0x3b00_0000, 0x1800_0000) {
        let target = address.wrapping_add_signed(signed(word, 5, 19) * 4);
        match (vector, size) {
            (true, _) | (false, 3) => {}
            (false, 1) => registers.set(first, Value::LoadedFrom(target)),
            (false, _) => registers.forget(first),
        }
        return Some(target);
    }
    if is(word, 0x3b00_0000, 0x3900_0000) {
        let scale = if vector {
            size | field(word, 23, 1) << 2
        } else {
            size
        };
        let target = known.map(|base| base.wrapping_add(u64::from(field(word, 10, 12)) << scale));
        single_destination(registers, word, target);
        return target;
    }
    if is(word, 0x3b00_0000, 0x3800_0000) {
        let mode = field(word, 10, 2);
        if field(word, 21, 1) == 1 {
            return match mode {
                // Base plus register: the base was reported when it was computed.
                2 => {
                    single_destination(registers, word, None);
                    None
                }
                // Atomic operations.
                0 => {
                    registers.forget(first);
                    known
                }
                // Loads with a signed base, which may be written back.
                _ => {
                    registers.forget(first);
                    registers.forget(base);
                    None
                }
            };
        }
        let distance = if mode == 1 { 0 } else { signed(word, 12, 9) };
        let target = known.map(|base| base.wrapping_add_signed(distance));
        if mode & 1 == 1 {
            registers.forget(base);
        }
        single_destination(registers, word, target);
        return target;
    }
    if is(word, 0x3a00_0000, 0x2800_0000) {
        let mode = field(word, 23, 2);
        let scale = if vector { 2 + size } else { 2 + (size >> 1) };
        let distance = if mode == 1 {
            0
        } else {
            signed(word, 15, 7) << scale
        };
        let target = known.map(|base| base.wrapping_add_signed(distance));
        if mode & 1 == 1 {
            registers.forget(base);
        }
        if field(word, 22, 1) == 1 && !vector {
            let loaded = if size == 2 { target } else { None };
            let value = |offset: u64| {
                loaded.map_or(Value::Unknown, |slot| {
                    Value::LoadedFrom(slot.wrapping_add(offset))
                })
            };
            registers.set(first, value(0));
            registers.set(second, value(8));
        }
        return target;
    }
    if is(word, 0xbe00_0000, 0x0c00_0000) {
        // Several vector registers at once.
        if field(word, 23, 1) == 1 {
            registers.forget(base);
        }
        return known;
    }
    if is(word, 0x3f00_0000, 0x0800_0000) {
        exclusive(registers, word);
        return known;
    }
    if is(word, 0x3f20_0c00, 0x1900_0000) {
        // Ordered loads and stores with a distance.
        let target = known.map(|base| base.wrapping_add_signed(signed(word, 12, 9)));
        single_destination(registers, word, target);
        return target;
    }
    // Copying and tagging instructions: any named register may change.
    for register in [first, base, second, field(word, 16, 5)] {
        registers.forget(register);
    }
    None
}

/// What exclusive and ordered loads and stores, and compare-and-swap, do to the registers.
fn exclusive(registers: &mut Registers, word: u32) {
    let (first, second, status) = (field(word, 0, 5), field(word, 10, 5), field(word, 16, 5));
    let (ordered, load, pair) = (
        field(word, 23, 1) == 1,
        field(word, 22, 1) == 1,
        field(word, 21, 1) == 1,
    );
    match (ordered, pair) {
        (true, false) if load => registers.forget(first),
        (true, false) => {}
        (true, true) => registers.forget(status),
        // Compare-and-swap of two registers.
        (false, true) if word >> 31 == 0 => {
            registers.forget(status);
            registers.forget(status | 1);
        }
        (false, _) if load => {
            registers.forget(first);
            if pair {
                registers.forget(second);
            }
        }
        (false, _) => registers.forget(status),
    }
}

/// The register a single load writes, when the instruction is a load at all.
fn single_destination(registers: &mut Registers, word: u32, target: Option<u64>) {
    let (destination, operation) = (field(word, 0, 5), field(word, 22, 2));
    let vector = field(word, 26, 1) == 1;
    match (vector, field(word, 30, 2), operation) {
        // Vector registers, stores and prefetches.
        (true, ..) | (_, _, 0) | (_, 3, 2) => {}
        (false, 3, 1) => {
            registers.set(
                destination,
                target.map_or(Value::Unknown, Value::LoadedFrom),
            );
        }
        (false, ..) => registers.forget(destination),
    }
}
