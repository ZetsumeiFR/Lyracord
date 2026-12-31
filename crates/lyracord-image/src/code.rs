//! What instructions refer to, for both processors.

mod arm64;
mod x86;

use crate::image::Architecture;

/// What code does with an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ReferenceKind {
    /// Computes the address, or loads the whole of it from a slot into a register.
    Address,
    Read,
    /// Writes, or reads and writes.
    Write,
    Call,
    /// Jumps from another function: a tail call, a stub, or a part the compiler moved away.
    Jump,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Branch {
    Call,
    Jump,
}

impl From<Branch> for ReferenceKind {
    fn from(branch: Branch) -> Self {
        match branch {
            Branch::Call => Self::Call,
            Branch::Jump => Self::Jump,
        }
    }
}

/// How one instruction uses the address that was found for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Use {
    Address,
    /// Loads a whole pointer from the address into a register that can hold it.
    Load,
    /// Any other read: a part, an extended or a vector value, a comparison.
    Read,
    Write,
    /// Branches to the address.
    Direct(Branch),
    /// Branches to the address that is stored at the address.
    Through(Branch),
}

/// Reports source and target of every reference in a piece of code. Jumps that stay inside the
/// piece are left out. `is_code` tells code of the image from data; apart from that the targets
/// are not checked.
pub(crate) fn scan(
    architecture: Architecture,
    code: &[u8],
    start: u64,
    is_code: &impl Fn(u64) -> bool,
    report: &mut impl FnMut(u64, u64),
) {
    match architecture {
        Architecture::X86_64 => x86::scan(code, start, report),
        Architecture::Arm64 => arm64::scan(code, start, is_code, report),
    }
}

/// How the first instruction uses the address a scan reports for it.
pub(crate) fn usage(architecture: Architecture, code: &[u8], address: u64) -> Option<Use> {
    match architecture {
        Architecture::X86_64 => x86::usage(code, address),
        Architecture::Arm64 => arm64::usage(crate::bytes::u32_at(code, 0)?),
    }
}

/// The size of the longest linker stub that is recognized.
pub(crate) fn stub_length(architecture: Architecture) -> usize {
    match architecture {
        Architecture::X86_64 => x86::STUB_LENGTH,
        Architecture::Arm64 => arm64::STUB_LENGTH,
    }
}

/// Where a linker stub leads. It stands between a caller and a function that the caller cannot
/// name: one of another library, or one too far away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stub {
    /// To the address in this slot.
    Slot(u64),
    /// To this address.
    Code(u64),
}

/// The stub the code starts with, if it does.
pub(crate) fn stub(
    architecture: Architecture,
    code: &[u8],
    address: u64,
    is_code: &impl Fn(u64) -> bool,
) -> Option<Stub> {
    match architecture {
        Architecture::X86_64 => x86::stub(code, address),
        Architecture::Arm64 => arm64::stub(code, address, is_code),
    }
}

/// How far before its final jump a stub can start.
pub(crate) fn stub_starts(architecture: Architecture) -> &'static [u64] {
    match architecture {
        Architecture::X86_64 => &[0, 4],
        Architecture::Arm64 => &[8],
    }
}
