//! Whether something was followed to its end.

use std::fmt;

/// An answer about everything that a value does. Something that was lost on the way can have done anything, so no
/// statement that it does *not* do something can be made without deciding what to do in that case. There is no
/// shortcut from here to an `Option` or a `bool` on purpose.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub(crate) enum Followed<T> {
    /// It was followed on every path to its end, so this is all.
    Whole(T),
    Lost(Lost),
}

/// Where the trail ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lost {
    /// The instruction. 0 when it is none in particular.
    pub(crate) at: u64,
    pub(crate) why: Why,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// An instruction that is not known, a jump whose target is not, or code that the image does not have.
    Code,
    /// More work than is allowed.
    Work,
    /// Memory at an address that was made from it in a way that is not followed.
    Address,
    /// It goes into memory as a part of something, or through an address that is not known.
    Memory,
    /// It is handed on as a part of something, or where two paths with different values meet.
    HandedOn,
    /// A call gets something that leads to it, and does something with it there or is not followed.
    Holder,
    /// Code that is not followed can see it on the stack.
    Stack,
    /// Calls inside calls, deeper than is followed.
    Depth,
}

impl fmt::Display for Lost {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.why {
            Why::Code => "code that is not understood",
            Why::Work => "more code than is followed",
            Why::Address => "an address that is calculated in an unknown way",
            Why::Memory => "a place in memory that is not followed",
            Why::HandedOn => "a call that gets something made from it",
            Why::Holder => "a call that gets what leads to it",
            Why::Stack => "a call that can see it on the stack",
            Why::Depth => "calls deeper than are followed",
        })
    }
}

impl<T> Followed<T> {
    pub(crate) fn map<U>(self, change: impl FnOnce(T) -> U) -> Followed<U> {
        match self {
            Self::Whole(whole) => Followed::Whole(change(whole)),
            Self::Lost(lost) => Followed::Lost(lost),
        }
    }

    /// The answer, or the error that the caller makes of a lost trail.
    pub(crate) fn or_else<E>(self, lost: impl FnOnce(Lost) -> E) -> Result<T, E> {
        match self {
            Self::Whole(whole) => Ok(whole),
            Self::Lost(trail) => Err(lost(trail)),
        }
    }
}

impl<T> From<Result<T, Lost>> for Followed<T> {
    fn from(result: Result<T, Lost>) -> Self {
        match result {
            Ok(whole) => Self::Whole(whole),
            Err(lost) => Self::Lost(lost),
        }
    }
}

/// The way back, for a question that asks others.
pub(super) fn followed<T>(answer: Followed<T>) -> Result<T, Lost> {
    answer.or_else(|lost| lost)
}
