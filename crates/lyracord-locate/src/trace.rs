//! What a function does with its arguments: which it uses, what it reads behind them, and whom it hands them to.
//!
//! Every path through the function is followed with what is known of each register and of each place on its stack. A
//! value that is not followed any more, because an instruction calculates with it or because paths with
//! different values meet, still has the names of all that it was made from. So the tracer knows what it has lost.
//!
//! There are two kinds of questions. That something *is* done, such as a call with this argument, is shown by one
//! place: [`Trace::calls`], [`Trace::seen_accesses`]. That something is *not* done needs all places, and those are only in a
//! [`Followed`]: [`Trace::uses_of`], [`Trace::uses_after`], [`Trace::given`], [`arguments_used`].
//!
//! Three things are not followed and not noticed either, because the code does not show them:
//! - the landing pads, which only a panic leads to: no instruction names them;
//! - what becomes of a value in memory that is not the stack, once it is read again from there under another name.
//!   To store it is a use, so whoever asks learns of that, and what is behind it counts as lost;
//! - two names for one address, such as two fields that hold the same pointer.

mod arguments;
mod follow;
mod followed;
mod holders;
mod stack;
mod state;
#[cfg(test)]
mod tests;
mod uses;
mod value;

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use lyracord_image::{Address, Architecture, Function, Image};

use crate::Search;
pub(crate) use arguments::{Found, arguments_used};
use followed::Why;
pub(crate) use followed::{Followed, Lost};
pub(crate) use uses::Uses;
pub(crate) use value::Value;
use value::{Book, Names};

/// The system's function for a thread's own variable on macOS, by its name in C.
const OWN_VARIABLE: &str = "_tlv_bootstrap";

/// The place in [`Uses::given`] of the address for a large result, behind eight arguments and eight fractions.
pub(crate) const LARGE_RESULT: u8 = 16;

/// An access to memory whose address is known from the arguments or from what a function returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Access {
    pub(crate) at: u64,
    /// The address that the place is counted from.
    pub(crate) base: Value,
    /// `None` when it is not a constant.
    pub(crate) distance: Option<u64>,
    pub(crate) size: u32,
    pub(crate) is_written: bool,
}

/// A whole register that goes to memory which is not the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stored {
    pub(crate) at: u64,
    pub(crate) value: Value,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum To {
    Function(Address),
    /// A function of another library, by the slot with its address.
    Import(Address),
    /// The address that was read from there.
    Method(Value),
    Unknown,
}

/// A call, or the jump to another function that a function ends with.
#[derive(Clone, Debug)]
pub(crate) struct Called {
    pub(crate) at: u64,
    pub(crate) to: To,
    /// What the registers for arguments hold, whether or not the function takes so many.
    pub(crate) arguments: [Value; 8],
    fractions: [Value; 8],
    large_result: Value,
    stack: Place,
}

impl Called {
    /// Everything that the function can get in a register, with its place: arguments, then fractions, then the address for
    /// a large result.
    fn values(&self) -> impl Iterator<Item = (u8, Value)> {
        let all = self.arguments.iter().chain(&self.fractions);
        (0..).zip(all.chain([&self.large_result]).copied())
    }
}

/// The stack at a call.
#[derive(Clone, Debug)]
struct Place {
    /// Where arguments for the function can start. `None` when it gets none there.
    pointer: Option<i64>,
    /// An address on it is in memory that is not the stack.
    is_kept: bool,
    /// The calls before this one that got an address on it.
    given: Names,
    places: Vec<(i64, u32, Value)>,
    anywhere: Names,
}

#[derive(Debug, Default)]
pub(crate) struct Trace {
    /// All calls, unless the trace is [lost](Self::given).
    pub(crate) calls: Vec<Called>,
    accesses: Vec<Access>,
    stored: Vec<Stored>,
    returned: Vec<(u64, [Value; 2])>,
    /// Where something made from these was used in a way that cannot be told.
    blurred: Vec<(u64, Why, Names)>,
    chosen: BTreeSet<u64>,
    /// A bit for each argument that an instruction uses.
    used: u32,
    /// An instruction uses something of which the names are not known any more.
    uses_anything: bool,
    takes_from_stack: bool,
    /// Where each instruction leads to.
    next: BTreeMap<u64, BTreeSet<u64>>,
    returns: BTreeSet<u64>,
    book: Book,
    lost: Option<Lost>,
}

impl Trace {
    /// What was understood of a function is there in any case. What was not only matters to those questions that
    /// are answered with a [`Followed`].
    pub(crate) fn new(search: &Search<'_>, function: Function) -> Rc<Self> {
        if let Some(known) = search.traces.borrow().get(&function.start) {
            return Rc::clone(known);
        }
        let trace = Rc::new(Self::with(search, function, &[]));
        let mut traces = search.traces.borrow_mut();
        traces.insert(function.start, Rc::clone(&trace));
        trace
    }

    /// The same, when these arguments are known to be numbers.
    pub(crate) fn with(search: &Search<'_>, function: Function, numbers: &[(usize, u64)]) -> Self {
        follow::follow(search, function, numbers, follow::MOST_WORK)
    }

    /// Accesses that were seen. That one is not among them says nothing: ask [`Self::uses_of`] for that.
    pub(crate) fn seen_accesses(&self) -> &[Access] {
        &self.accesses
    }

    /// The arguments in general registers that instructions of the function itself use, a bit for each.
    pub(crate) fn own_arguments(&self) -> Followed<u32> {
        if self.uses_anything {
            return Followed::Lost(Lost {
                at: 0,
                why: Why::Work,
            });
        }
        self.is_whole().map(|()| self.used & 0xff)
    }

    /// Whether every path was followed to its end.
    fn is_whole(&self) -> Followed<()> {
        match self.lost {
            None => Followed::Whole(()),
            Some(lost) => Followed::Lost(lost),
        }
    }

    /// Where jumps through a table lead with the numbers that were given, and whether the function can still return
    /// from each, rather than end the program.
    pub(crate) fn choices(&self) -> Followed<Vec<bool>> {
        let returns = |place: &u64| {
            self.returns.contains(place) || !self.after(*place).is_disjoint(&self.returns)
        };
        self.is_whole()
            .map(|()| self.chosen.iter().map(returns).collect())
    }

    /// What is given in this place to a function, when every call gives the same.
    pub(crate) fn given(&self, to: To, place: usize) -> Followed<Option<Value>> {
        self.is_whole().map(|()| {
            let mut given = self.calls.iter().filter(|call| call.to == to);
            let first = given.next()?.arguments[place];
            given
                .all(|call| call.arguments[place] == first)
                .then_some(first)
        })
    }

    /// The instructions that can follow one, whatever lies between.
    fn after(&self, address: u64) -> BTreeSet<u64> {
        let mut found = BTreeSet::new();
        let mut pending = vec![address];
        while let Some(address) = pending.pop() {
            for next in self.next.get(&address).into_iter().flatten() {
                if found.insert(*next) {
                    pending.push(*next);
                }
            }
        }
        found
    }
}

/// The slots for the system's function or variable of this name in C.
pub(crate) fn import_slots(image: &Image, name: &str) -> Vec<Address> {
    image.import_slots(&import_name(image, name))
}

pub(crate) fn import_name(image: &Image, name: &str) -> String {
    match image.architecture() {
        Architecture::X86_64 => name.to_owned(),
        Architecture::Arm64 => format!("_{name}"),
    }
}
