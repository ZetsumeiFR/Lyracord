//! How many arguments a function takes, as its code shows it.

use lyracord_image::{Address, Function, ReferenceKind};

use super::followed::{Followed, Lost, Why};
use super::value::Book;
use super::{Called, LARGE_RESULT, OWN_VARIABLE, To, Trace, Value, import_slots};
use crate::Search;

/// Functions that are looked through for an argument that is only handed on.
const MOST_FUNCTIONS: usize = 256;
/// Calls inside calls that are looked through for it.
const DEPTH: usize = 24;

/// Functions that are asked for what they leave in a register when they call another one.
const MOST_CALLERS: usize = 32;
/// The same before anything else is known of it.
const FEW_CALLERS: usize = 4;

/// Registers for numbers, which come first, and as many for fractions.
const REGISTERS: u32 = 8;
/// A bit for each of both kinds, and for the address of a large result.
const ALL: u32 = 0x1_ffff;

/// How many arguments functions of the system take.
const SYSTEM: [(&str, u8); 13] = [
    ("malloc", 1),
    ("free", 1),
    ("calloc", 2),
    ("realloc", 2),
    ("posix_memalign", 3),
    ("memcpy", 3),
    ("memmove", 3),
    ("memset", 3),
    ("memcmp", 3),
    ("bcmp", 3),
    ("dispatch_async_f", 3),
    ("_Unwind_Resume", 1),
    (OWN_VARIABLE, 1),
];

/// What a function takes, in the order of the processor's convention.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Arguments {
    /// The highest one in a general register counts.
    pub(crate) count: u32,
    /// Whether it takes any in a register for fractions.
    pub(crate) takes_fractions: bool,
    /// Whether it may take the address for a large result in a register of its own.
    pub(crate) takes_large_result: bool,
    /// Whether it takes any on the stack, which only happens when all registers are taken.
    pub(crate) takes_from_stack: bool,
}

/// The arguments that a function uses, or hands on to one that does.
///
/// One that is only handed to code which is not followed is lost, unless a caller shows that there is none: it leaves
/// in the register what another function left there.
pub(crate) fn arguments_used(search: &Search<'_>, function: Function) -> Followed<Arguments> {
    let found = Usage::new(search).of(function);
    let general = found.used & 0xff;
    let count = u32::BITS - general.leading_zeros();
    // Below the last one that is used, all others are arguments too.
    let is_open = (count..2 * REGISTERS).any(|argument| found.lost >> argument & 1 == 1);
    if let Some(lost) = found.why.filter(|_| is_open) {
        return Followed::Lost(lost);
    }
    Followed::Whole(Arguments {
        count,
        takes_fractions: found.used >> REGISTERS & 0xff != 0,
        takes_large_result: (found.used | found.lost) >> u32::from(LARGE_RESULT) & 1 == 1,
        takes_from_stack: found.takes_from_stack,
    })
}

/// The same for what is called, when it is a function of the client.
fn known_arguments(search: &Search<'_>, to: To) -> Followed<Arguments> {
    let unknown = Followed::Lost(Lost {
        at: 0,
        why: Why::Code,
    });
    match to {
        To::Function(target) => match search.image().function_at(target) {
            Some(function) => arguments_used(search, function),
            None => unknown,
        },
        To::Import(slot) => match system_arguments(search, slot) {
            Some(count) => Followed::Whole(Arguments {
                count: count.into(),
                takes_fractions: false,
                takes_large_result: false,
                takes_from_stack: false,
            }),
            None => unknown,
        },
        To::Method(_) | To::Unknown => unknown,
    }
}

/// Whether what is called gets arguments on the stack. A function that ends by jumping to another one leaves them to
/// that.
pub(super) fn takes_from_stack(search: &Search<'_>, to: To, depth: usize) -> Followed<bool> {
    let lost = |why| Followed::Lost(Lost { at: 0, why });
    let target = match to {
        To::Import(_) => return known_arguments(search, to).map(|known| known.takes_from_stack),
        To::Method(_) | To::Unknown => return lost(Why::Code),
        To::Function(target) => search.image().function_at(target),
    };
    let (Some(target), Some(depth)) = (target, depth.checked_sub(1)) else {
        return lost(Why::Depth);
    };
    let trace = Trace::new(search, target);
    if let Followed::Lost(lost) = trace.is_whole() {
        return Followed::Lost(lost);
    }
    let mut takes = trace.takes_from_stack;
    for call in trace
        .calls
        .iter()
        .filter(|call| trace.returns.contains(&call.at))
    {
        match takes_from_stack(search, call.to, depth) {
            Followed::Whole(of_last) => takes |= of_last,
            Followed::Lost(lost) => return Followed::Lost(lost),
        }
    }
    Followed::Whole(takes)
}

/// Whether it is shown that a function does not take the argument in this place.
pub(super) fn is_unused(search: &Search<'_>, to: To, place: u8) -> bool {
    match known_arguments(search, to) {
        Followed::Whole(arguments) => match place {
            LARGE_RESULT => !arguments.takes_large_result,
            place if u32::from(place) < REGISTERS => u32::from(place) >= arguments.count,
            _ => !arguments.takes_fractions,
        },
        // Then it counts as one that takes it.
        Followed::Lost(_) => false,
    }
}

fn system_arguments(search: &Search<'_>, slot: Address) -> Option<u8> {
    let known = SYSTEM
        .iter()
        .find(|(name, _)| import_slots(search.image(), name).contains(&slot));
    known.map(|(_, count)| *count)
}

/// A bit for each argument: in general registers first, then for fractions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Found {
    used: u32,
    /// Handed to code that is not followed.
    lost: u32,
    /// The first reason for one that is lost.
    why: Option<Lost>,
    takes_from_stack: bool,
}

impl Found {
    fn lose(&mut self, arguments: u32, at: u64, why: Why) {
        self.lost |= arguments;
        self.why.get_or_insert(Lost { at, why });
    }

    fn lost(at: u64, why: Why) -> Self {
        let mut found = Self::default();
        found.lose(ALL, at, why);
        found
    }
}

struct Usage<'search, 'image> {
    search: &'search Search<'image>,
    /// Functions that are being asked, each called by the one before, with what is known of them so far.
    open: Vec<(Function, Found)>,
    /// The first one of those that one behind it calls again. What is found out meanwhile is not the last word.
    circle: usize,
    /// How many were asked.
    asked: usize,
}

impl<'search, 'image> Usage<'search, 'image> {
    fn new(search: &'search Search<'image>) -> Self {
        Self {
            search,
            open: Vec::new(),
            circle: usize::MAX,
            asked: 0,
        }
    }

    fn of(&mut self, function: Function) -> Found {
        if let Some(known) = self.search.arguments.borrow().get(&function.start) {
            return *known;
        }
        let place = self.open.iter().position(|(open, _)| *open == function);
        if let Some(place) = place {
            self.circle = self.circle.min(place);
            return self.open[place].1;
        }
        self.asked += 1;
        if self.open.len() == DEPTH || self.asked > MOST_FUNCTIONS {
            // With less work before it, another question may learn more.
            self.circle = 0;
            return Found::lost(function.start.0, Why::Depth);
        }
        let trace = Trace::new(self.search, function);
        let mut found = Found {
            used: trace.used,
            takes_from_stack: trace.takes_from_stack,
            ..Found::default()
        };
        if let Some(lost) = trace.lost {
            found.lose(ALL, lost.at, lost.why);
        } else if trace.uses_anything {
            found.lose(ALL, function.start.0, Why::Work);
        }
        // Most registers hold no argument, and a caller often shows that at once.
        let left = left_by_callers(self.search, function, ALL & !found.used, FEW_CALLERS);
        let place = self.open.len();
        self.open.push((function, found));
        // A function that leads to itself is asked again with what it has shown, until that is all.
        loop {
            let before = found;
            for call in &trace.calls {
                self.handed_on(&trace, call, left, &mut found);
            }
            self.open[place].1 = found;
            if found == before || self.circle > place {
                break;
            }
        }
        self.open.pop();
        found.lost &= !(found.used | left);
        if found.lost != 0 {
            found.lost &= !left_by_callers(self.search, function, found.lost, MOST_CALLERS);
        }
        if self.circle >= place {
            self.circle = usize::MAX;
            self.search
                .arguments
                .borrow_mut()
                .insert(function.start, found);
        }
        found
    }

    /// Adds what a call shows of the arguments that are not known to be used, and not known to be `left` over.
    fn handed_on(&mut self, trace: &Trace, call: &Called, left: u32, found: &mut Found) {
        for (place, value) in call.values() {
            let own = match value {
                Value::Mixed(names) if Book::is_full(names) => ALL,
                Value::Mixed(names) => trace.book.arguments(names),
                _ => value.as_argument(),
            };
            let open = own & !found.used & !left;
            if open == 0 {
                continue;
            }
            let of_target = self.of_target(call);
            if of_target.used >> place & 1 == 1 {
                found.used |= open;
            } else if of_target.lost >> place & 1 == 1 {
                // One that was put into this place was meant to be taken: it was in another one, or the calls before
                // would have left something else here. One that always was there may be left over.
                let is_put = value.as_argument() != 0
                    && (value.as_argument() != 1 << place || call.arguments.contains(&Value::Left));
                if is_put {
                    found.used |= open;
                } else {
                    found.lose(open, call.at, Why::HandedOn);
                }
            }
        }
    }

    fn of_target(&mut self, call: &Called) -> Found {
        let unknown = Found::lost(call.at, Why::HandedOn);
        match call.to {
            To::Function(target) => match self.search.image().function_at(target) {
                Some(target) => self.of(target),
                None => unknown,
            },
            To::Import(slot) => match system_arguments(self.search, slot) {
                Some(count) => Found {
                    used: (1 << count) - 1,
                    ..Found::default()
                },
                None => unknown,
            },
            To::Method(_) | To::Unknown => unknown,
        }
    }
}

/// Which of these arguments a function does not take, as a caller shows: it calls the function with what another
/// function has left in the register. A compiler fills every register that the function takes.
fn left_by_callers(
    search: &Search<'_>,
    function: Function,
    mut open: u32,
    most_callers: usize,
) -> u32 {
    let image = search.image();
    let calls = search.index().calls_to(function.start);
    let mut callers: Vec<_> = calls
        .iter()
        .filter(|call| call.kind == ReferenceKind::Call)
        .filter_map(|call| image.function_at(call.source))
        .collect();
    callers.sort_unstable_by_key(|caller| (caller.end.0 - caller.start.0, caller.start));
    callers.dedup();
    let mut left = 0;
    for caller in callers.into_iter().take(most_callers) {
        let trace = Trace::new(search, caller);
        for call in trace
            .calls
            .iter()
            .filter(|call| call.to == To::Function(function.start))
        {
            for (argument, value) in call.values() {
                if value == Value::Left {
                    left |= open & 1 << argument;
                }
            }
        }
        open &= !left;
        if open == 0 {
            break;
        }
    }
    left
}
