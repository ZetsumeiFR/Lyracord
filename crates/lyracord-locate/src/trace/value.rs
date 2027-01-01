//! What is known of a register or a place on the stack, and what it was made from when that is all.

use lyracord_image::{Address, Image};

/// Addresses behind each other that are followed: a closure, its task, the methods, one of them.
const STEPS: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    /// Made from nothing that the function got, was returned or read behind that.
    Unrelated,
    /// What a called function left in a register that is not its result. No code uses that.
    Left,
    /// A number, or an address in the image.
    Number(u64),
    /// Exactly this: where it starts, the distances at which an address was read from there, one behind the other,
    /// and what was added to the last one.
    Of(Root, Steps, u64),
    /// Made from these, in a way that is not followed or on paths that differ.
    Mixed(Names),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Root {
    Argument(u8),
    /// An argument in a register for fractions.
    Fraction(u8),
    /// The address for a large result, where it has a register of its own.
    LargeResult,
    /// What the call at this address returned, then the second part of it.
    Result(u64),
    Second(u64),
    /// The content of a slot that the image does not know: another library's function or variable.
    Slot(u64),
    /// The stack as it was when the function began.
    Stack,
    /// Anything that the call at this address was given, or had already: it knew an address on the stack and can have
    /// put it there.
    Put(u64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Steps {
    distances: [u64; STEPS],
    count: usize,
}

impl Value {
    /// The stack pointer at the start.
    pub(super) const STACK: Self = Self::of(Root::Stack);

    pub(super) const fn of(root: Root) -> Self {
        let steps = Steps {
            distances: [0; STEPS],
            count: 0,
        };
        Self::Of(root, steps, 0)
    }

    pub(crate) fn of_argument(argument: u8) -> Self {
        Self::of(Root::Argument(argument))
    }

    /// What a function gets in a place of [`Called::values`](super::Called::values).
    pub(super) fn in_place(place: u8) -> Self {
        Self::of(match place {
            0..8 => Root::Argument(place),
            8..16 => Root::Fraction(place - 8),
            _ => Root::LargeResult,
        })
    }

    /// The number of the argument that this is, unchanged.
    pub(crate) fn argument(self) -> Option<u8> {
        match self {
            Self::Of(Root::Argument(argument), Steps { count: 0, .. }, 0) => Some(argument),
            _ => None,
        }
    }

    /// The two parts of what the call at this address returned.
    pub(crate) fn results_of(call: u64) -> [Self; 2] {
        [Self::of(Root::Result(call)), Self::of(Root::Second(call))]
    }

    /// The addresses that lead to this, the nearest one last.
    pub(super) fn ways(self) -> Vec<Self> {
        let Self::Of(root, steps, _) = self else {
            return Vec::new();
        };
        let shorter = |count| {
            let mut distances = [0; STEPS];
            distances[..count].copy_from_slice(&steps.distances[..count]);
            Self::Of(root, Steps { distances, count }, 0)
        };
        (0..steps.count).map(shorter).collect()
    }

    /// The same thing for a function that gets its `holder`, one of its [`ways`](Self::ways), with this added as
    /// `argument`.
    pub(super) fn behind(self, holder: Self, argument: Self, added: u64) -> Self {
        let (Self::Of(_, steps, distance), Self::Of(_, before, _)) = (self, holder) else {
            return Self::Unrelated;
        };
        let rest = steps.distances[before.count..steps.count].iter();
        let inside = rest.fold(argument.plus(added.wrapping_neg()), |inside, distance| {
            inside.field(*distance)
        });
        inside.plus(distance)
    }

    /// Whether this is a variable of the program, or behind one.
    pub(super) fn is_in_program(self) -> bool {
        matches!(self, Self::Of(Root::Slot(_), ..))
    }

    /// Whether a call made this, so that it can be an address on the stack if the call knew one.
    pub(super) fn is_made_by_call(self) -> bool {
        matches!(
            self,
            Self::Mixed(_) | Self::Of(Root::Result(_) | Root::Second(_), ..)
        )
    }

    /// Where the call was that returned this.
    pub(crate) fn result_of(self) -> Option<u64> {
        match self {
            Self::Of(Root::Result(call), Steps { count: 0, .. }, 0) => Some(call),
            _ => None,
        }
    }

    pub(crate) fn slot(self) -> Option<Address> {
        match self {
            Self::Of(Root::Slot(slot), Steps { count: 0, .. }, 0) => Some(Address(slot)),
            _ => None,
        }
    }

    /// How far from the start of the stack this is, as an address on it.
    pub(super) fn on_stack(self) -> Option<i64> {
        match self {
            Self::Of(Root::Stack, Steps { count: 0, .. }, distance) => Some(distance.cast_signed()),
            _ => None,
        }
    }

    /// The bit of an argument that this is, whatever was added: see [`Book::arguments`].
    pub(super) fn as_argument(self) -> u32 {
        match self {
            Self::Of(Root::Argument(argument), Steps { count: 0, .. }, _) => 1 << argument,
            Self::Of(Root::Fraction(argument), Steps { count: 0, .. }, _) => 1 << (8 + argument),
            Self::Of(Root::LargeResult, Steps { count: 0, .. }, _) => 1 << 16,
            _ => 0,
        }
    }

    /// Whether [`field`](Self::field) can name what is behind it and behind that.
    pub(crate) fn has_methods(self) -> bool {
        matches!(self, Self::Of(_, steps, _) if steps.count + 1 < STEPS)
    }

    /// Whether [`field`](Self::field) can name what is behind it.
    pub(super) fn has_field(self) -> bool {
        matches!(self, Self::Of(_, steps, _) if steps.count < STEPS)
    }

    pub(crate) fn plus(self, more: u64) -> Self {
        match self {
            Self::Number(number) => Self::Number(number.wrapping_add(more)),
            Self::Of(root, steps, distance) => Self::Of(root, steps, distance.wrapping_add(more)),
            // With nothing added it still is what was left.
            Self::Left if more == 0 => Self::Left,
            Self::Left | Self::Unrelated => Self::Unrelated,
            Self::Mixed(names) => Self::Mixed(names),
        }
    }

    /// What is stored at this distance behind the address that this is. Only something exact has one.
    pub(crate) fn field(self, distance: u64) -> Self {
        let Self::Of(root, mut steps, before) = self else {
            return Self::Unrelated;
        };
        assert!(steps.count < STEPS, "no proof looks deeper");
        steps.distances[steps.count] = before.wrapping_add(distance);
        steps.count += 1;
        Self::Of(root, steps, 0)
    }

    /// The address without what was added to it, and that distance.
    pub(super) fn split(self) -> (Self, u64) {
        match self {
            Self::Of(root, steps, distance) => (Self::Of(root, steps, 0), distance),
            Self::Unrelated | Self::Left | Self::Number(_) | Self::Mixed(_) => (self, 0),
        }
    }
}

/// How many names a [`Book`] has room for. The last bit of [`Names`] stands for all others.
const MOST_NAMES: usize = 127;

/// A set of names in a [`Book`], one bit for each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Names(u128);

impl Names {
    pub(super) const NONE: Self = Self(0);
    /// Once the book is full, everything.
    const ANY: Self = Self(1 << MOST_NAMES);

    pub(super) fn and(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    fn iter(self) -> impl Iterator<Item = usize> {
        (0..MOST_NAMES).filter(move |place| self.0 >> place & 1 == 1)
    }

    pub(super) fn value(self) -> Value {
        if self == Self::NONE {
            Value::Unrelated
        } else {
            Value::Mixed(self)
        }
    }
}

/// Something exact that other values are made from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Name {
    root: Root,
    steps: Steps,
    /// Not it, but something that was read at an unknown place behind it.
    is_behind: bool,
}

/// The names that a walk through one function has given.
#[derive(Debug, Default)]
pub(crate) struct Book(Vec<Name>);

impl Book {
    fn name(&mut self, name: Name) -> Names {
        let place = self.0.iter().position(|known| *known == name);
        let place = place.unwrap_or_else(|| {
            self.0.push(name);
            self.0.len() - 1
        });
        if place < MOST_NAMES {
            Names(1 << place)
        } else {
            Names::ANY
        }
    }

    /// What a value is made from.
    pub(super) fn of(&mut self, value: Value) -> Names {
        match value {
            Value::Unrelated | Value::Left | Value::Number(_) => Names::NONE,
            Value::Of(root, steps, _) => self.name(Name {
                root,
                steps,
                is_behind: false,
            }),
            Value::Mixed(names) => names,
        }
    }

    /// What is read at an unknown place behind something made from these.
    pub(super) fn behind(&mut self, names: Names) -> Names {
        let mut behind = Names(names.0 & Names::ANY.0);
        for place in names.iter() {
            let name = Name {
                is_behind: true,
                ..self.0[place]
            };
            behind = behind.and(self.name(name));
        }
        behind
    }

    /// The content of eight bytes at an exact address that is not on the stack.
    pub(super) fn load(&mut self, image: &Image, from: Value) -> Value {
        match from {
            Value::Unrelated | Value::Left => Value::Unrelated,
            Value::Number(slot) => match image.pointer_at(Address(slot)) {
                Some(target) => Value::Number(target.0),
                None => Value::of(Root::Slot(slot)),
            },
            Value::Of(_, Steps { count: STEPS, .. }, _) | Value::Mixed(_) => {
                let names = self.of(from);
                self.behind(names).value()
            }
            Value::Of(..) => from.field(0),
        }
    }

    /// What is known where a path with one value meets one with another.
    pub(super) fn join(&mut self, one: Value, other: Value) -> Value {
        if one == other {
            return one;
        }
        self.of(one).and(self.of(other)).value()
    }

    /// Whether one of these can be the value itself, with anything added to it.
    pub(super) fn can_be(&self, names: Names, value: Value) -> bool {
        let Value::Of(root, steps, _) = value else {
            return false;
        };
        Self::is_full(names)
            || names.iter().any(|place| {
                let name = self.0[place];
                let count = name.steps.count;
                let is_start = name.root == root
                    && count <= steps.count
                    && name.steps.distances[..count] == steps.distances[..count];
                is_start && name.is_behind == (count < steps.count)
            })
    }

    /// Whether these stand for anything, because there was no room for more names.
    pub(super) fn is_full(names: Names) -> bool {
        names.0 & Names::ANY.0 != 0
    }

    /// The calls that can have put it there.
    pub(super) fn calls(&self, names: Names) -> impl Iterator<Item = u64> {
        names.iter().filter_map(|place| match self.0[place].root {
            Root::Put(call) => Some(call),
            _ => None,
        })
    }

    /// Whether an address on the stack is among these.
    pub(super) fn has_stack(&self, names: Names) -> bool {
        self.can_be(names, Value::STACK)
    }

    /// The arguments that are among these themselves: in registers for numbers, then in those for fractions, then the
    /// address for a large result. When it
    /// [`is_full`](Self::is_full) there can be more.
    pub(super) fn arguments(&self, names: Names) -> u32 {
        let names = names.iter().map(|place| self.0[place]);
        names
            .filter(|name| name.steps.count == 0 && !name.is_behind)
            .fold(0, |all, name| match name.root {
                Root::Argument(number) => all | 1 << number,
                Root::Fraction(number) => all | 1 << (8 + number),
                Root::LargeResult => all | 1 << 16,
                Root::Result(_) | Root::Second(_) | Root::Slot(_) | Root::Stack | Root::Put(_) => {
                    all
                }
            })
    }
}
