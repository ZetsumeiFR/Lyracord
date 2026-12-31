//! What the instruction-set modules decide about an entry, in terms the engine shares.

use crate::HookError;

/// Start addresses allowed for a trampoline page, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Window {
    pub lo: u64,
    pub hi: u64,
}

impl Window {
    /// Pages whose every byte is within `reach` of `anchor` in both directions, with room for a
    /// relative displacement measured from the end of an instruction.
    pub(crate) fn around(anchor: u64, reach: u64, page: u64) -> Self {
        let margin = reach - 2 * page;
        Self {
            lo: anchor.saturating_sub(margin),
            hi: anchor.saturating_add(margin),
        }
    }

    /// The pages allowed by both windows.
    pub(crate) fn within(self, other: Self) -> Result<Self, HookError> {
        let both = Self {
            lo: self.lo.max(other.lo),
            hi: self.hi.min(other.hi),
        };
        if both.lo <= both.hi {
            Ok(both)
        } else {
            Err(HookError::NoNearMemory)
        }
    }
}

/// One instruction that moves from the entry into the trampoline.
pub(crate) struct Moved<I> {
    /// Offset from the start of the function.
    pub offset: usize,
    pub insn: I,
}

/// The decision about a function entry.
pub(crate) struct Entry<I> {
    /// Bytes of landing pad left in place at the entry; the patch starts after them.
    pub keep: usize,
    pub moved: Vec<Moved<I>>,
    /// Bytes from `keep` to the first instruction that stays.
    pub moved_len: usize,
    /// Where the trampoline page may go.
    pub window: Window,
}

/// Where the trampoline goes and what the hook jumps to.
#[derive(Clone, Copy)]
pub(crate) struct Placement {
    /// Address of the function.
    pub pc: u64,
    /// Start of the trampoline page.
    pub page: u64,
    pub detour: u64,
}

/// A trampoline page and the patch that jumps to it.
pub(crate) struct Built {
    /// The page's contents from its start.
    pub bytes: Vec<u8>,
    /// Offset of the trampoline in the page.
    pub trampoline: usize,
    /// The bytes written at the entry, after the kept landing pad.
    pub patch: Vec<u8>,
}

/// How an instruction uses an address relative to itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Use {
    /// Control continues there: a loop back to the entry would run the detour again.
    Jump,
    /// A call, or the address taken as a value: the entry itself is fine, anything after it is not.
    Refer,
}

/// Refuses an instruction at `from` that uses `to` inside `[start, end)`, the bytes the hook
/// replaces (a jump to `start` included, a call to `start` or its address allowed).
pub(crate) fn check_use(
    start: u64,
    end: u64,
    (from, to): (u64, u64),
    how: Use,
) -> Result<(), HookError> {
    let inside = match how {
        Use::Jump => start <= to && to < end,
        Use::Refer => start < to && to < end,
    };
    if inside {
        return Err(HookError::BranchIntoPatch {
            from: offset(start, from),
            to: offset(start, to),
        });
    }
    Ok(())
}

/// The offset of `at` in a function starting at `start`; both lie within the function.
pub(crate) fn offset(start: u64, at: u64) -> usize {
    usize::try_from(at - start).expect("offsets inside a function fit in usize")
}
