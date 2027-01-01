//! What instructions do, in the few terms that matter for a computed jump and for [`crate::trace`].
//!
//! Each processor has a module that translates. What it does not know becomes [`Operation::Other`] with
//! every register the instruction may change, or [`Control::Unknown`] when it may lead elsewhere.

mod arm64;
mod flow;
mod x86;

use lyracord_image::{Architecture, Function, Image};

pub(crate) use flow::{Base, Flow, Meaning, Touch};

/// A general register of either processor, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Register(u8);

impl Register {
    pub(crate) const COUNT: usize = 32;

    pub(crate) fn index(self) -> usize {
        usize::from(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Instruction {
    pub(crate) address: u64,
    /// Where the next one starts.
    pub(crate) next: u64,
    pub(crate) operation: Operation,
    /// A bit for each register that may hold something else afterwards.
    changed: u32,
    /// Whether a branch behind it can still use the comparison before it.
    pub(crate) keeps_comparison: bool,
    pub(crate) control: Control,
    /// Everything it takes and leaves. `None` when it is not known.
    pub(crate) flow: Option<Flow>,
}

impl Instruction {
    pub(crate) fn is_computed_jump(&self) -> bool {
        match self.control {
            Control::JumpToRegister(_) | Control::JumpThrough(_) | Control::Unknown => true,
            Control::Next
            | Control::Call
            | Control::Jump(_)
            | Control::Branch { .. }
            | Control::Return
            | Control::Stop => false,
        }
    }

    /// Whether the instruction does nothing with a target that a register holds but copy it or jump to it.
    pub(crate) fn hands_target_on(&self) -> bool {
        self.is_computed_jump()
            || matches!(
                self.operation,
                Operation::Copy {
                    extension: Extension::None,
                    ..
                }
            )
    }

    pub(crate) fn changed(&self) -> impl Iterator<Item = Register> {
        flow::Registers(self.changed.into()).iter()
    }
}

/// The calculations that are followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operation {
    /// Anything else.
    Other,
    /// Any calculation whose result is not followed, but is a number up to this one.
    Limited {
        to: Register,
        highest: u64,
    },
    Compare(Comparison),
    Form {
        to: Register,
        address: u64,
    },
    Copy {
        to: Register,
        from: Register,
        extension: Extension,
    },
    Move {
        to: Register,
        from: Register,
        distance: u64,
    },
    Load {
        to: Register,
        load: Load,
    },
    /// Two whole registers from places that follow each other, as arm64 loads them.
    LoadPair {
        to: [Option<Register>; 2],
        load: Load,
    },
    Sum {
        to: Register,
        first: Register,
        second: Register,
        extension: Extension,
        factor: u32,
    },
}

/// How the whole register is made from a part of another one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Extension {
    None,
    Sign32,
    Zero { bytes: u8 },
}

/// The low bits of a register are compared with a number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Comparison {
    pub(crate) register: Register,
    pub(crate) bits: u8,
    pub(crate) with: u64,
}

/// When a branch is taken, as numbers without a sign.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Condition {
    Below,
    NotBelow,
    Above,
    NotAbove,
    /// Anything else. It says nothing about the register.
    Other,
}

/// What is added to the address of a load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Offset {
    pub(crate) register: Register,
    /// How the whole number is made from the register before it is multiplied.
    pub(crate) extension: Extension,
    pub(crate) factor: u32,
}

/// A load that fills a whole register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Load {
    pub(crate) base: Place,
    pub(crate) index: Option<Offset>,
    pub(crate) distance: u64,
    pub(crate) size: u8,
    pub(crate) is_signed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Fixed(u64),
    Register(Register),
}

/// Where the processor goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Control {
    Next,
    /// Behind the call, unless the function that is called never returns.
    Call,
    Jump(u64),
    /// There, or to the next instruction.
    Branch {
        target: u64,
        condition: Condition,
    },
    JumpToRegister(Register),
    /// To the address that the load gives.
    JumpThrough(Load),
    Return,
    /// The processor stops with an error.
    Stop,
    Unknown,
}

/// The instructions of a piece of code, one after the other. `None` when the image does not have them.
pub(crate) fn read(image: &Image, piece: Function) -> Option<Vec<Instruction>> {
    let length = usize::try_from(piece.end.0.checked_sub(piece.start.0)?).ok()?;
    let code = image.bytes(piece.start, length)?;
    Some(match image.architecture() {
        Architecture::X86_64 => x86::read(code, piece.start.0),
        Architecture::Arm64 => arm64::read(code, piece.start.0),
    })
}

/// The registers in which a function gets its arguments.
pub(crate) fn arguments(image: &Image) -> impl Iterator<Item = Register> {
    match image.architecture() {
        Architecture::X86_64 => x86::ARGUMENTS,
        Architecture::Arm64 => arm64::ARGUMENTS,
    }
    .iter()
    .copied()
    .map(Register)
}

/// The registers in which a function gets fractions, and numbers that are as long as a vector.
pub(crate) fn fractions() -> impl Iterator<Item = Register> {
    // XMM0 to XMM7, and V0 to V7.
    (0..8).map(|number| Register(flow::VECTORS + number))
}

/// The register with the address for a result that is too large for registers, where that is no argument.
pub(crate) fn large_result(image: &Image) -> Option<Register> {
    match image.architecture() {
        Architecture::X86_64 => None,
        // X8.
        Architecture::Arm64 => Some(Register(8)),
    }
}

/// The registers in which a function leaves its result, in two parts when there are two.
pub(crate) fn results(image: &Image) -> [Register; 2] {
    match image.architecture() {
        // RAX and RDX.
        Architecture::X86_64 => [Register(0), Register(2)],
        Architecture::Arm64 => [Register(0), Register(1)],
    }
}

/// The stack pointer, which has no number in an [`Operation`].
pub(crate) fn stack(image: &Image) -> Register {
    match image.architecture() {
        Architecture::X86_64 => Register(x86::STACK),
        Architecture::Arm64 => Register(arm64::NONE),
    }
}

/// How far behind the stack pointer at its start a function finds arguments that had no register.
pub(crate) fn stack_arguments(image: &Image) -> i64 {
    match image.architecture() {
        // The address to return to comes first.
        Architecture::X86_64 => 8,
        Architecture::Arm64 => 0,
    }
}

/// The registers that a called function may leave changed.
pub(crate) fn changed_by_call(image: &Image) -> impl Iterator<Item = Register> {
    let changed = match image.architecture() {
        // All vectors.
        Architecture::X86_64 => u64::from(x86::CHANGED_BY_CALL) | 0xffff_ffff << 32,
        // The lower half of V8 to V15 is kept.
        Architecture::Arm64 => u64::from(arm64::CHANGED_BY_CALL) | 0xffff_00ff << 32,
    };
    flow::Registers(changed).iter()
}

/// Every address the piece can form, whatever path leads there. On arm64 that takes two instructions, and
/// each first half is combined with each second one that can follow it. `None` when that is more than `most`.
pub(crate) fn formed(
    image: &Image,
    piece: Function,
    instructions: &[Instruction],
    most: u64,
) -> Option<Vec<u64>> {
    let mut formed: Vec<_> = instructions
        .iter()
        .filter_map(|instruction| match instruction.operation {
            Operation::Form { address, .. } => Some(address),
            _ => None,
        })
        .collect();
    if image.architecture() == Architecture::Arm64 {
        let length = usize::try_from(piece.end.0.checked_sub(piece.start.0)?).ok()?;
        let code = image.bytes(piece.start, length)?;
        formed.extend(arm64::joined_halves(code, piece.start.0, most)?);
    }
    Some(formed)
}

/// Different registers for tests.
#[cfg(test)]
pub(crate) fn registers() -> [Register; 4] {
    [0, 1, 2, 3].map(Register)
}
