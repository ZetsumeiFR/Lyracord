//! The arm64 instructions that form an address, and what every other one does to the registers.
//!
//! An address takes two instructions: `ADRP` gives the 4 KiB page, a later one adds the rest. The
//! scan follows such values through one piece of code from top to bottom and forgets a register
//! when an instruction may have changed it, and all of them where a branch can arrive.

mod registers;
mod word;

use self::registers::{Registers, Value, step};
use self::word::{field, is, signed};
use super::{Branch, Stub, Use};
use crate::bytes::u32_at;

/// `ADRP`, `LDR` or `ADD`, `BR`.
pub(super) const STUB_LENGTH: usize = 12;

/// The target of a branch that names it, and whether it is a call.
fn branch(word: u32, address: u64) -> Option<(Branch, u64)> {
    let (kind, words) = if is(word, 0x7c00_0000, 0x1400_0000) {
        (
            if word >> 31 == 1 {
                Branch::Call
            } else {
                Branch::Jump
            },
            signed(word, 0, 26),
        )
    } else if is(word, 0xff00_0000, 0x5400_0000) || is(word, 0x7e00_0000, 0x3400_0000) {
        (Branch::Jump, signed(word, 5, 19))
    } else if is(word, 0x7e00_0000, 0x3600_0000) {
        (Branch::Jump, signed(word, 5, 14))
    } else {
        return None;
    };
    Some((kind, address.wrapping_add_signed(words * 4)))
}

fn is_unconditional(word: u32) -> bool {
    is(word, 0xfc00_0000, 0x1400_0000)
}

/// Where branches inside the piece arrive, one bit per instruction.
fn arrivals(code: &[u8], start: u64) -> Vec<u64> {
    let count = code.len() / 4;
    let mut arrivals = vec![0_u64; count.div_ceil(64)];
    for (word, address) in words(code, start) {
        if let Some((Branch::Jump, target)) = branch(word, address)
            && let Ok(index) = usize::try_from(target.wrapping_sub(start) / 4)
            && index < count
        {
            arrivals[index / 64] |= 1 << (index % 64);
        }
    }
    arrivals
}

fn words(code: &[u8], start: u64) -> impl Iterator<Item = (u32, u64)> {
    code.as_chunks::<4>()
        .0
        .iter()
        .zip((start..).step_by(4))
        .map(|(bytes, address)| (u32::from_le_bytes(*bytes), address))
}

pub(super) fn scan(
    code: &[u8],
    start: u64,
    is_code: &impl Fn(u64) -> bool,
    report: &mut impl FnMut(u64, u64),
) {
    let arrivals = arrivals(code, start);
    let inside = start..start + code.len() as u64;
    let mut registers = Registers::UNKNOWN;
    for (index, (word, address)) in words(code, start).enumerate() {
        if arrivals[index / 64] >> (index % 64) & 1 == 1 {
            registers = Registers::UNKNOWN;
        }
        if let Some((kind, target)) = branch(word, address) {
            if kind == Branch::Call || !inside.contains(&target) {
                report(address, target);
            }
            if kind == Branch::Call {
                registers.forget_after_call();
            } else if is_unconditional(word) {
                registers = Registers::UNKNOWN;
            }
        } else {
            let through = register_target(&registers, word, is_code).map(|target| match target {
                Stub::Code(address) | Stub::Slot(address) => address,
            });
            if let Some(target) = step(&mut registers, word, address).or(through) {
                report(address, target);
            }
        }
    }
}

/// Where a branch through a register leads: to code the register names, or to what a slot holds.
/// Every query asks here, so that all of them see the same targets. A value stored in the code is
/// no slot, because the loader sets no pointers there.
fn register_target(
    registers: &Registers,
    word: u32,
    is_code: &impl Fn(u64) -> bool,
) -> Option<Stub> {
    if !matches!(usage(word), Some(Use::Through(_))) {
        return None;
    }
    match registers.get(field(word, 5, 5)) {
        Value::Address(target) if is_code(target) => Some(Stub::Code(target)),
        Value::LoadedFrom(slot) if !is_code(slot) => Some(Stub::Slot(slot)),
        Value::Address(_) | Value::LoadedFrom(_) | Value::Unknown => None,
    }
}

pub(super) fn usage(word: u32) -> Option<Use> {
    if let Some((kind, _)) = branch(word, 0) {
        return Some(Use::Direct(kind));
    }
    if is(word, 0xfe00_0000, 0xd600_0000) {
        return match field(word, 21, 3) {
            0 => Some(Use::Through(Branch::Jump)),
            1 => Some(Use::Through(Branch::Call)),
            _ => None,
        };
    }
    if matches!(field(word, 25, 4), 0b1000 | 0b1001) {
        return Some(Use::Address);
    }
    if loads_pointer(word) {
        return Some(Use::Load);
    }
    // Compare-and-swap of one and of two registers writes, with every ordering.
    if is(word, 0x3fa0_0000, 0x08a0_0000) || is(word, 0xbfa0_0000, 0x0820_0000) {
        return Some(Use::Write);
    }
    let single = is(word, 0x3a00_0000, 0x3800_0000) || is(word, 0x3f00_0000, 0x1900_0000);
    let atomic = is(word, 0x3b20_0c00, 0x3820_0000);
    let loads = if is(word, 0x3b00_0000, 0x1800_0000) {
        true
    } else if single && field(word, 26, 1) == 0 {
        // The ordered load LDAPR shares its form with the atomic operations.
        !atomic && field(word, 22, 2) != 0 || is(word, 0x3fff_fc00, 0x38bf_c000)
    } else {
        field(word, 22, 1) == 1
    };
    Some(if loads { Use::Read } else { Use::Write })
}

/// Whether the instruction loads eight bytes into the first register it names, unextended.
fn loads_pointer(word: u32) -> bool {
    const ZERO: u32 = 31;
    if field(word, 0, 5) == ZERO {
        return false;
    }
    // The forms with one register, 64 bits wide, that are loads.
    let whole = is(word, 0xffc0_0000, 0xf940_0000) // ldr with a distance
        || is(word, 0xffe0_0000, 0xf840_0000) // ldur, ldtr, ldr with write-back
        || is(word, 0xffe0_0c00, 0xd940_0000) // ldapur
        || is(word, 0xffff_fc00, 0xf8bf_c000); // ldapr
    let literal = is(word, 0xff00_0000, 0x5800_0000);
    // ldxr, ldaxr, ldlar and ldar; then ldxp and ldaxp.
    let ordered = is(word, 0xff60_0000, 0xc840_0000) || is(word, 0xffe0_0000, 0xc860_0000);
    // ldp and ldnp of two 64-bit registers.
    let pair = is(word, 0xfe40_0000, 0xa840_0000);
    whole || literal || ordered || pair
}

pub(super) fn stub(code: &[u8], address: u64, is_code: &impl Fn(u64) -> bool) -> Option<Stub> {
    let (page, load, jump) = (u32_at(code, 0)?, u32_at(code, 4)?, u32_at(code, 8)?);
    if !is(page, 0x9f00_0000, 0x9000_0000) || usage(jump) != Some(Use::Through(Branch::Jump)) {
        return None;
    }
    let mut registers = Registers::UNKNOWN;
    step(&mut registers, page, address);
    step(&mut registers, load, address + 4);
    register_target(&registers, jump, is_code)
}

#[cfg(test)]
mod tests;
