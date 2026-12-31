use thiserror::Error;

/// Why a hook was not installed or not removed. A refusal changes nothing; after a failed system
/// call the previous bytes of the target were put back.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HookError {
    /// The function is shorter than the jump that would replace its entry.
    #[error("the function has {available} bytes, the hook needs {needed}")]
    TooShort { needed: usize, available: usize },
    /// The bytes at `offset` of the function are not an instruction this engine understands, or
    /// the function's length cuts an instruction.
    #[error("the bytes at offset {offset} are not a known instruction")]
    Undecodable { offset: usize },
    /// The instruction at `offset` would move into the trampoline but cannot run there.
    #[error("the instruction at offset {offset} cannot be moved: {reason}")]
    Unmovable { offset: usize, reason: &'static str },
    /// The instruction at offset `from` branches to or refers to offset `to`, inside the bytes the
    /// hook replaces or at the entry it would loop through.
    #[error("the instruction at offset {from} refers to offset {to}, inside the replaced bytes")]
    BranchIntoPatch { from: usize, to: usize },
    /// Code outside the function jumps to offset `to` (see [`OutsideJumps`](crate::OutsideJumps)),
    /// one of the bytes the hook replaces.
    #[error("code outside the function jumps to offset {to}, inside the replaced bytes")]
    OutsideJump { to: usize },
    /// `address`, listed in [`OutsideJumps`](crate::OutsideJumps), is not in executable memory of
    /// this process: the list does not hold absolute addresses.
    #[error(
        "the listed address {address:#x} is not code of this process; absolute ones are needed"
    )]
    OutsideAddress { address: usize },
    /// The bytes are already part of a hook.
    #[error("these bytes are already part of a hook")]
    AlreadyHooked,
    /// No free page is within reach of the function for its trampoline.
    #[error("no free memory is close enough to the function for a trampoline")]
    NoNearMemory,
    /// Removal: the patched bytes are no longer the ones the hook wrote. They are left alone.
    #[error("the hooked bytes were changed by someone else and are left as they are")]
    Overwritten,
    /// A system call failed; the previous state was restored, unless undoing it failed too (see the
    /// errors of [`Hook::install`](crate::Hook::install) and [`Hook::remove`](crate::Hook::remove)).
    #[error("{call} failed with code {code}")]
    System { call: &'static str, code: i32 },
    /// A system call failed, and restoring the protection of the code failed twice: the code page
    /// holds its previous bytes but is not executable.
    #[error("{call} failed with code {code} while restoring the protection of the code")]
    ProtectionLost { call: &'static str, code: i32 },
}
