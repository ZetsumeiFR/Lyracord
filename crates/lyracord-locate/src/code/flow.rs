//! Everything that an instruction takes and leaves, for [`crate::trace`].
//!
//! Nothing may be missing here: what the tracer is not told, it cannot know to be lost. So an instruction that is
//! not known has no [`Flow`] at all, and a register or a place that is only perhaps used is listed.

use super::Register;

/// A bit for each register: 32 general ones with the stack pointer among them, then 32 for vectors.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Registers(pub(super) u64);

/// The number of the first vector register.
pub(super) const VECTORS: u8 = 32;

impl Registers {
    pub(crate) fn iter(self) -> impl Iterator<Item = Register> {
        (0..64_u8)
            .filter(move |number| self.0 >> number & 1 == 1)
            .map(Register)
    }

    pub(super) fn with(self, register: Option<Register>) -> Self {
        Self(self.0 | register.map_or(0, |register| 1 << register.0))
    }

    #[cfg(test)]
    pub(super) fn numbers(self) -> Vec<usize> {
        self.iter().map(Register::index).collect()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Flow {
    /// Those whose content matters to it, addresses included. A call does not list what the function takes.
    pub(crate) read: Registers,
    /// Those that may hold something else afterwards, apart from what a called function changes.
    pub(crate) written: Registers,
    /// Those among `written` of which a part stays as it was.
    pub(crate) partly: Registers,
    /// Those among `read` whose content may go into a result or to memory. The others only form an address.
    pub(crate) data: Registers,
    pub(crate) touches: [Option<Touch>; 2],
    pub(crate) meaning: Meaning,
    /// What is added to a register besides: the stack pointer of a push, the base of a load on arm64.
    pub(crate) moved: Option<(Register, u64)>,
}

/// An access to memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Touch {
    pub(crate) base: Base,
    /// A register that is added to the base.
    pub(crate) index: Option<Register>,
    /// From the base. `None` when it is not a constant.
    pub(crate) distance: Option<u64>,
    /// At least as many bytes as are used. 0 when that is not known, and then the distance is not either.
    pub(crate) size: u32,
    pub(crate) is_read: bool,
    pub(crate) is_written: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Base {
    Fixed(u64),
    Register(Register),
    /// The thread's own memory.
    Thread,
}

/// What is known exactly of the result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Meaning {
    /// Something made from all that is read.
    Other,
    Number {
        to: Register,
        number: u64,
    },
    /// Also a copy, which adds nothing.
    Add {
        to: Register,
        from: Register,
        distance: u64,
    },
    /// Whole registers out of memory, one behind the other.
    Load([Option<Register>; 2]),
    /// Whole registers to memory, one behind the other. `None` for a number.
    Store([Option<Register>; 2]),
}

impl Flow {
    pub(super) const NOTHING: Self = Self {
        read: Registers(0),
        written: Registers(0),
        partly: Registers(0),
        data: Registers(0),
        touches: [None; 2],
        meaning: Meaning::Other,
        moved: None,
    };

    /// Whether all it does is to give another register the same value.
    pub(crate) fn is_copy(&self) -> bool {
        matches!(self.meaning, Meaning::Add { distance: 0, .. })
    }
}
