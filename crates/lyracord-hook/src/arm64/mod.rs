//! arm64: the entry's first instruction moves into the trampoline.
//!
//! The entry gets one `b` to a relay in the trampoline page, which loads the detour's address into
//! x16 and branches there; the page is placed within ±128 MiB of the entry. A BTI landing pad at
//! the entry stays in place and the patch follows it. PACIASP and PACIBSP move with the frame
//! they sign: the trampoline runs with the caller's SP and LR, so the function's own
//! authentication at return still matches. A relocated form out of reach from the trampoline
//! becomes an absolute one through x16, which AAPCS64 leaves free at a function entry.

pub(crate) mod decode;
mod emit;
#[cfg(test)]
mod entry_tests;
#[cfg(test)]
mod limit_tests;
#[cfg(test)]
mod tests;

use decode::{Insn, decode, is_landing_pad};
use emit::{Assembler, BR_SCRATCH, LANDING_PAD, LINK, MOV_SCRATCH, SCRATCH};

use crate::HookError;
use crate::plan::{Built, Entry, Moved, Placement, Use, Window, check_use};

/// How far `b` reaches.
pub(crate) const REACH: u64 = 1 << 27;
/// Bytes the hook writes at the entry: one instruction.
pub(crate) const PATCH_LEN: usize = 4;
/// Offset of the trampoline in its page, after the 16-byte relay.
const TRAMPOLINE: usize = 16;

fn words(bytes: &[u8]) -> impl Iterator<Item = u32> + '_ {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes(*chunk))
}

/// Refuses an entry whose first moved word cannot run from the trampoline.
fn check_movable(insn: Insn, at: usize) -> Result<(), HookError> {
    let reason = match insn {
        Insn::AuthenticatedCall(_) => {
            "an authenticated call cannot be given the original return address"
        }
        Insn::SignsAddress(_) => "it signs or checks the return address with its own address",
        Insn::Unknown(_) => "it is not a known instruction",
        Insn::Plain(_)
        | Insn::Branch { .. }
        | Insn::Conditional { .. }
        | Insn::Adr { .. }
        | Insn::Adrp { .. }
        | Insn::Literal { .. }
        | Insn::CallRegister { .. } => return Ok(()),
    };
    Err(HookError::Unmovable { offset: at, reason })
}

/// Decides which entry instruction moves, refusing entries that cannot be hooked.
pub(crate) fn prepare(bytes: &[u8], pc: u64, page: u64) -> Result<Entry<Insn>, HookError> {
    let keep = if words(bytes).next().is_some_and(is_landing_pad) {
        4
    } else {
        0
    };
    let needed = keep + PATCH_LEN;
    if bytes.len() < needed {
        return Err(HookError::TooShort {
            needed,
            available: bytes.len(),
        });
    }
    if bytes.len() % 4 != 0 {
        return Err(HookError::Undecodable {
            offset: bytes.len() - bytes.len() % 4,
        });
    }
    let start = pc + keep as u64;
    let moved = decode(
        words(&bytes[keep..])
            .next()
            .expect("needed bytes are present"),
        start,
    );
    check_movable(moved, keep)?;
    let patch_end = pc + needed as u64;
    for (index, word) in words(bytes).enumerate() {
        let at = pc + 4 * index as u64;
        let how = match decode(word, at) {
            Insn::Branch { link: false, .. } | Insn::Conditional { .. } => Use::Jump,
            Insn::Branch { link: true, .. } | Insn::Adr { .. } | Insn::Literal { .. } => Use::Refer,
            Insn::Unknown(_) => return Err(HookError::Undecodable { offset: 4 * index }),
            Insn::Adrp { .. }
            | Insn::Plain(_)
            | Insn::CallRegister { .. }
            | Insn::AuthenticatedCall(_)
            | Insn::SignsAddress(_) => {
                continue;
            }
        };
        let target = decode(word, at)
            .reference()
            .expect("relative forms have a target");
        check_use(pc, patch_end, (at, target), how)?;
    }
    // The patch branches from `start` to the page, the trampoline back to the next word.
    let window =
        Window::around(start, REACH, page).within(Window::around(start + 4, REACH, page))?;
    Ok(Entry {
        keep,
        moved: vec![Moved {
            offset: keep,
            insn: moved,
        }],
        moved_len: PATCH_LEN,
        window,
    })
}

/// Emits `insn`, which ran at `pc`, at the assembler's position.
fn relocate(asm: &mut Assembler, insn: Insn, pc: u64) {
    let resume = pc + 4;
    match insn {
        Insn::Plain(word) => asm.word(word),
        Insn::Branch { link, target } => {
            if link {
                asm.load(LINK, resume);
            }
            asm.jump(target);
        }
        Insn::CallRegister { rn } => {
            asm.word(MOV_SCRATCH | rn << 16);
            asm.load(LINK, resume);
            asm.word(BR_SCRATCH);
        }
        Insn::Conditional {
            word,
            field,
            target,
        } => {
            if let Some(near) = emit::retarget(word, field.bits(), asm.pc(), target) {
                asm.word(near);
            } else if let Some(skip) = emit::skip_unless(word, field) {
                asm.word(skip);
                asm.load(SCRATCH, target);
                asm.word(BR_SCRATCH);
            } else {
                asm.jump(target);
            }
        }
        Insn::Adr { rd, target } => match emit::adr(rd, asm.pc(), target) {
            Some(near) => asm.word(near),
            None => asm.load(rd, target),
        },
        Insn::Adrp { rd, target } => match emit::adrp(rd, asm.pc(), target) {
            Some(near) => asm.word(near),
            None => asm.load(rd, target),
        },
        Insn::Literal { word, kind, target } => match emit::retarget(word, 19, asm.pc(), target) {
            Some(near) => asm.word(near),
            None => {
                asm.load(SCRATCH, target);
                asm.word(emit::load_from_scratch(kind, word & 31));
            }
        },
        Insn::AuthenticatedCall(_) | Insn::SignsAddress(_) | Insn::Unknown(_) => {
            unreachable!("prepare refuses entries that start with {insn:?}")
        }
    }
}

/// Writes the relay and the trampoline for `entry` into a page at `at.page`.
pub(crate) fn build(entry: &Entry<Insn>, at: Placement) -> Result<Built, HookError> {
    let mut relay = Assembler::new(at.page);
    relay.load(SCRATCH, at.detour);
    relay.word(BR_SCRATCH);
    let mut bytes = relay.finish();
    let mut trampoline = Assembler::new(at.page + TRAMPOLINE as u64);
    if entry.keep > 0 {
        trampoline.word(LANDING_PAD);
    }
    for Moved { offset, insn } in &entry.moved {
        relocate(&mut trampoline, *insn, at.pc + *offset as u64);
    }
    trampoline.jump(at.pc + (entry.keep + entry.moved_len) as u64);
    bytes.extend(trampoline.finish());
    let patch = emit::branch(at.pc + entry.keep as u64, at.page).ok_or(HookError::NoNearMemory)?;
    Ok(Built {
        bytes,
        trampoline: TRAMPOLINE,
        patch: patch.to_le_bytes().to_vec(),
    })
}
