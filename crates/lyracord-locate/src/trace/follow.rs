//! The way through a function: each path with what is known of the registers and the stack on it.

mod notes;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use lyracord_image::{Address, Call, Function, Image, ReferenceKind};

use super::followed::{Lost, Why};
use super::state::State;
use super::value::{Book, Value};
use super::{OWN_VARIABLE, To, Trace, import_slots};
use crate::Search;
use crate::body::Body;
use crate::code::{self, Control, Instruction};

/// Instructions that are followed before the rest of a function counts as lost. An instruction takes a few
/// microseconds.
pub(super) const MOST_WORK: usize = 1 << 17;

/// Functions of the system that never come back.
const NEVER_RETURN: [&str; 6] = [
    "_Unwind_Resume",
    "abort",
    "exit",
    "_exit",
    "__stack_chk_fail",
    "__assert_fail",
];

/// Whether this gives the address of a variable that each thread has for itself, on macOS. It changes no register but
/// the one of its result, and compilers rely on that.
fn is_own_variable(image: &Image, to: To) -> bool {
    matches!(to, To::Import(slot) if import_slots(image, OWN_VARIABLE).contains(&slot))
}

/// Follows a function in which these arguments are known to be numbers.
pub(super) fn follow(
    search: &Search<'_>,
    function: Function,
    numbers: &[(usize, u64)],
    most_work: usize,
) -> Trace {
    let image = search.image();
    let mut state = State::at_entry(image);
    for (argument, number) in numbers {
        if let Some(register) = code::arguments(image).nth(*argument) {
            state.set(register, Value::Number(*number));
        }
    }
    let mut follower = Follower {
        search,
        function,
        body: None,
        code: BTreeMap::new(),
        calls: BTreeMap::new(),
        states: BTreeMap::new(),
        pending: BTreeSet::new(),
        returning: HashMap::new(),
        book: Book::default(),
        lost: None,
    };
    follower.arrive(function.start.0, state);
    follower.run(most_work)
}

struct Follower<'search, 'image> {
    search: &'search Search<'image>,
    function: Function,
    /// Once a jump through a table asks for it.
    body: Option<Body>,
    /// The instructions of the function and of the parts that the compiler put elsewhere.
    code: BTreeMap<u64, Instruction>,
    calls: BTreeMap<u64, Call>,
    states: BTreeMap<u64, State>,
    /// The next one is the first in the code, so that what comes before is mostly known.
    pending: BTreeSet<u64>,
    /// Whether the functions that were asked for can come back.
    returning: HashMap<Address, bool>,
    book: Book,
    /// Where the function was not followed any further.
    lost: Option<Lost>,
}

/// Where an instruction leads, as far as the function goes.
#[derive(Default)]
struct Ways {
    next: Vec<u64>,
    call: Option<To>,
    returns: bool,
    is_chosen: bool,
}

impl Ways {
    fn only(next: Vec<u64>) -> Self {
        Self {
            next,
            ..Self::default()
        }
    }

    fn ends_with(to: To) -> Self {
        Self {
            call: Some(to),
            returns: true,
            ..Self::default()
        }
    }
}

impl<'image> Follower<'_, 'image> {
    fn image(&self) -> &'image Image {
        self.search.image()
    }

    fn lose(&mut self, at: u64, why: Why) {
        self.lost.get_or_insert(Lost { at, why });
    }

    fn add(&mut self, address: u64) -> Option<()> {
        let function = self.image().function_at(Address(address))?;
        let instructions = code::read(self.image(), function)?.into_iter();
        self.code
            .extend(instructions.map(|instruction| (instruction.address, instruction)));
        let calls = self.image().calls_from(function.start).into_iter();
        self.calls.extend(calls.map(|call| (call.source.0, call)));
        self.code.contains_key(&address).then_some(())
    }

    fn run(mut self, most_work: usize) -> Trace {
        let mut work = 0;
        while let Some(address) = self.pending.pop_first() {
            work += 1;
            if work > most_work {
                self.lose(address, Why::Work);
                break;
            }
            let (Some(state), Some(instruction)) = (
                self.states.get(&address).cloned(),
                self.code.get(&address).copied(),
            ) else {
                self.lose(address, Why::Code);
                continue;
            };
            let (Some(ways), Some(flow)) = (self.ways(&instruction, &state), instruction.flow)
            else {
                self.lose(address, Why::Code);
                continue;
            };
            let image = self.image();
            let mut after = state.after(&mut self.book, image, &instruction, &flow);
            if let (Control::Call, Some(to)) = (instruction.control, ways.call) {
                if is_own_variable(image, to) {
                    after.after_own_variable(image, address);
                } else {
                    after.after_call(&mut self.book, image, address);
                }
            }
            for next in ways.next {
                self.arrive(next, after.clone());
            }
        }
        let mut trace = Trace::default();
        for (address, state) in std::mem::take(&mut self.states) {
            if let Some(instruction) = self.code.get(&address).copied() {
                self.note(&mut trace, instruction, &state);
            }
        }
        trace.lost = self.lost;
        trace.book = self.book;
        trace
    }

    fn arrive(&mut self, address: u64, state: State) {
        if !self.code.contains_key(&address) && self.add(address).is_none() {
            return self.lose(address, Why::Code);
        }
        let Some(known) = self.states.get_mut(&address) else {
            self.states.insert(address, state);
            self.pending.insert(address);
            return;
        };
        let mut joined = known.clone();
        joined.join(&mut self.book, &state);
        if *known != joined {
            *known = joined;
            self.pending.insert(address);
        }
    }

    /// Whether an address is where another function starts, rather than a part of this one.
    fn is_other(&self, address: u64) -> bool {
        if self.code.contains_key(&address) {
            return false;
        }
        let function = self.image().function_at(Address(address));
        if function.is_none_or(|function| function.start.0 != address) {
            return false;
        }
        let uses = self.search.index().references_to(Address(address));
        uses.iter().any(|user| user.kind == ReferenceKind::Call)
            || !self.image().pointer_slots(Address(address)).is_empty()
    }

    fn named(&self, address: u64) -> To {
        match self.calls.get(&address) {
            Some(Call {
                target: Some(target),
                ..
            }) => To::Function(*target),
            Some(Call {
                slot: Some(slot), ..
            }) => To::Import(*slot),
            _ => To::Unknown,
        }
    }

    fn callee(&self, instruction: &Instruction, state: &State) -> To {
        let named = self.named(instruction.address);
        if named != To::Unknown {
            return named;
        }
        let Some(flow) = instruction.flow else {
            return To::Unknown;
        };
        // On x86_64 the address is read by the call itself, otherwise a register has it: the only one that is read
        // besides the stack pointer.
        let value = match flow.touches[0] {
            Some(touch) => match (state.address(&touch), touch.distance) {
                (address @ Value::Of(..), Some(_)) if address.has_field() => address.field(0),
                _ => Value::Unrelated,
            },
            None => {
                let stack = code::stack(self.image());
                let mut read = flow.read.iter().filter(|one| *one != stack);
                read.next().map_or(Value::Unrelated, |one| state.get(one))
            }
        };
        match value {
            Value::Number(target) => To::Function(Address(target)),
            Value::Of(..) => To::Method(value),
            Value::Unrelated | Value::Left | Value::Mixed(_) => To::Unknown,
        }
    }

    /// Whether a function can come back. What follows a call that cannot is no part of its path.
    fn can_return(&mut self, to: To) -> bool {
        match to {
            To::Import(slot) => {
                let image = self.image();
                !NEVER_RETURN
                    .iter()
                    .any(|name| import_slots(image, name).contains(&slot))
            }
            To::Method(_) | To::Unknown => true,
            To::Function(target) => {
                if let Some(known) = self.returning.get(&target) {
                    return *known;
                }
                let can_return = self.has_way_back(target);
                self.returning.insert(target, can_return);
                can_return
            }
        }
    }

    /// Whether some instruction of a function returns, or leads to other code that could.
    fn has_way_back(&self, target: Address) -> bool {
        let image = self.image();
        let Some(function) = image.function_at(target) else {
            return true;
        };
        let Some(instructions) = code::read(image, function) else {
            return true;
        };
        let is_outside = |target: u64| target < function.start.0 || target >= function.end.0;
        instructions
            .iter()
            .any(|instruction| match instruction.control {
                Control::Jump(target) | Control::Branch { target, .. } => is_outside(target),
                Control::Return
                | Control::JumpToRegister(_)
                | Control::JumpThrough(_)
                | Control::Unknown => true,
                Control::Next | Control::Call | Control::Stop => false,
            })
    }

    fn ways(&mut self, instruction: &Instruction, state: &State) -> Option<Ways> {
        let next = instruction.next;
        Some(match instruction.control {
            Control::Next => Ways::only(vec![next]),
            Control::Call => {
                let to = self.callee(instruction, state);
                // Nothing of the function follows one that never comes back.
                let goes_on = self.code.contains_key(&next) && self.can_return(to);
                let next = goes_on.then_some(next);
                Ways {
                    call: Some(to),
                    ..Ways::only(next.into_iter().collect())
                }
            }
            Control::Jump(target) => self.jump(instruction, target),
            Control::Branch { target, .. } => {
                let mut ways = self.jump(instruction, target);
                ways.next.push(next);
                ways
            }
            Control::Return => Ways {
                returns: true,
                ..Ways::default()
            },
            Control::Stop => Ways::default(),
            Control::JumpToRegister(register) => match state.get(register) {
                Value::Number(target) if !self.is_other(target) => Ways {
                    is_chosen: true,
                    ..Ways::only(vec![target])
                },
                _ => match self.choices(instruction.address) {
                    Some(targets) => Ways::only(targets),
                    None => self.leave(instruction, state)?,
                },
            },
            Control::JumpThrough(_) => self.leave(instruction, state)?,
            Control::Unknown => return None,
        })
    }

    /// Every target of a jump through a table.
    fn choices(&mut self, jump: u64) -> Option<Vec<u64>> {
        let (search, function) = (self.search, self.function);
        let body = self.body.get_or_insert_with(|| Body::new(search, function));
        Some(body.choices(jump)?.iter().copied().collect())
    }

    /// The last thing that a function does, when the target is no name in its code.
    fn leave(&self, instruction: &Instruction, state: &State) -> Option<Ways> {
        match self.callee(instruction, state) {
            To::Unknown => None,
            to => Some(Ways::ends_with(to)),
        }
    }

    /// A jump by name: inside the function, or the last thing it does. It can lead there through a stub.
    fn jump(&self, instruction: &Instruction, target: u64) -> Ways {
        let target = match self.named(instruction.address) {
            To::Function(target) => target.0,
            to @ To::Import(_) => return Ways::ends_with(to),
            To::Method(_) | To::Unknown => target,
        };
        if self.is_other(target) {
            Ways::ends_with(To::Function(Address(target)))
        } else {
            Ways::only(vec![target])
        }
    }
}
