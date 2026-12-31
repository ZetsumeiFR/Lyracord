//! Where a computed jump may get its target from: the closed list, and what the code has to prove.
//!
//! A computed jump is understood only when its target comes from a [`Source`]. Everything else leaves the
//! function out: another calculation, an instruction that is not known, a value that was saved and loaded
//! again, and two paths that bring different values. There is no case that accepts by default. `Value`
//! holds what is proven about a register, every calculation that is not listed here gives
//! [`Value::Unknown`], and [`Source::of`] names each value, so a new one has to be decided on.

use crate::code::{
    Comparison, Condition, Extension, Instruction, Load, Operation, Place, Register,
};
use crate::limit::Limit;

/// The closed list.
///
/// | Source | What the code has to prove |
/// | --- | --- |
/// | The return | nothing; it is no computed jump, the caller's code follows |
/// | [`Source::Named`] | the code forms the address itself and only copies it |
/// | [`Source::Table`] | start: the code forms it, a constant distance included; entry: the load reads 1, 2 or 4 bytes, and the index moves by exactly that; sign: 4 bytes with, fewer without; unit: 4 bytes count bytes, fewer count instructions of four bytes; base: the code forms it, and the sum is that address and that entry |
/// | [`Source::Outside`] | the pointer was passed in, or comes out of a fixed slot, such as an import, or out of an object at a constant distance from such a pointer |
///
/// What a table holds and where it ends, and that a pointer from outside is none of the function's own labels,
/// is checked in `body`. The rule for both is at `outside_jumps`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Named(u64),
    Table(Table),
    Outside,
}

/// A table of distances that follow each other directly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Table {
    pub(crate) start: u64,
    /// What the distances count from.
    pub(crate) base: u64,
    /// The bytes of an entry. Those of 4 bytes hold signed distances in bytes, smaller ones hold
    /// distances in instructions of four bytes, without a sign.
    pub(crate) size: u8,
    /// The highest index, when a check of it on every path proves one.
    pub(crate) last: Option<u64>,
}

/// What is proven about a register, on every path that leads to an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    Unknown,
    /// This address, which the code forms.
    Address(u64),
    /// A whole pointer that the function was given, or that it found at a constant place.
    Outside,
    /// An entry of a table that starts here, at an index that is a whole number of entries.
    Entry {
        start: u64,
        size: u8,
        is_signed: bool,
        last: Option<u64>,
    },
    /// The sum of an address and an entry.
    Target(Table),
}

impl Source {
    /// The source a jump to this value has, if it is on the list.
    pub(crate) fn of(value: Value) -> Option<Self> {
        match value {
            Value::Address(address) => Some(Self::Named(address)),
            Value::Target(table) => Some(Self::Table(table)),
            Value::Outside => Some(Self::Outside),
            Value::Unknown | Value::Entry { .. } => None,
        }
    }
}

impl Value {
    /// What holds when either of two paths was taken.
    pub(crate) fn or(self, other: Self) -> Self {
        match (self, other) {
            (
                Self::Entry {
                    start,
                    size,
                    is_signed,
                    last,
                },
                Self::Entry {
                    last: other_last, ..
                },
            ) => {
                let either = last.zip(other_last).map(|(one, other)| one.max(other));
                let entry = |last| Self::Entry {
                    start,
                    size,
                    is_signed,
                    last,
                };
                if entry(other_last) == other {
                    entry(either)
                } else {
                    Self::Unknown
                }
            }
            (Self::Target(one), Self::Target(two)) => {
                let last = one.last.zip(two.last).map(|(one, two)| one.max(two));
                if (Table { last, ..one }) == (Table { last, ..two }) {
                    Self::Target(Table { last, ..one })
                } else {
                    Self::Unknown
                }
            }
            (same, other) if same == other => same,
            _ => Self::Unknown,
        }
    }

    fn extended(self, extension: Extension) -> Self {
        match (extension, self) {
            (Extension::None, value) => value,
            (
                Extension::Sign32,
                Self::Entry {
                    start,
                    size: 4,
                    last,
                    ..
                },
            ) => Self::Entry {
                start,
                size: 4,
                is_signed: true,
                last,
            },
            // Smaller entries without a sign are not negative.
            (
                Extension::Sign32,
                entry @ Self::Entry {
                    is_signed: false, ..
                },
            ) => entry,
            (
                Extension::Zero { bytes },
                entry @ Self::Entry {
                    size,
                    is_signed: false,
                    ..
                },
            ) if size <= bytes => entry,
            (Extension::Sign32 | Extension::Zero { .. }, _) => Self::Unknown,
        }
    }

    /// The sum of this address and an entry that is multiplied first.
    fn plus(self, entry: Self, factor: u32) -> Self {
        match (self, entry) {
            (
                Self::Address(base),
                Self::Entry {
                    start,
                    size,
                    is_signed,
                    last,
                },
            ) => match (size, is_signed, factor) {
                (4, true, 1) | (1 | 2, false, 4) => Self::Target(Table {
                    start,
                    base,
                    size,
                    last,
                }),
                _ => Self::Unknown,
            },
            _ => Self::Unknown,
        }
    }
}

/// What is proven about all registers. The stack pointer is never followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct State {
    values: [Value; Register::COUNT],
    limits: [Limit; Register::COUNT],
    /// The comparison that a branch would use now.
    comparison: Option<Comparison>,
}

impl State {
    pub(crate) const UNKNOWN: Self = Self {
        values: [Value::Unknown; Register::COUNT],
        limits: [Limit::NONE; Register::COUNT],
        comparison: None,
    };

    /// At the entry of a function, whose arguments are in these registers.
    pub(crate) fn at_entry(arguments: impl IntoIterator<Item = Register>) -> Self {
        let mut state = Self::UNKNOWN;
        for argument in arguments {
            state.values[argument.index()] = Value::Outside;
        }
        state
    }

    pub(crate) fn get(&self, register: Register) -> Value {
        self.values[register.index()]
    }

    pub(crate) fn holds_target(&self) -> bool {
        let is_target = |value: &Value| matches!(value, Value::Target(_));
        self.values.iter().any(is_target)
    }

    /// What is left behind a jump, where its target has served.
    pub(crate) fn without_target(&self) -> Self {
        let values = self.values.map(|value| match value {
            Value::Target(_) => Value::Unknown,
            Value::Unknown | Value::Address(_) | Value::Outside | Value::Entry { .. } => value,
        });
        Self { values, ..*self }
    }

    pub(crate) fn or(&self, other: &Self) -> Self {
        let index = std::array::from_fn(|index| index);
        Self {
            values: index.map(|index: usize| self.values[index].or(other.values[index])),
            limits: index.map(|index: usize| self.limits[index].or(other.limits[index])),
            comparison: self
                .comparison
                .filter(|comparison| other.comparison == Some(*comparison)),
        }
    }

    /// What holds on one side of a branch.
    pub(crate) fn behind(&self, condition: Condition, is_taken: bool) -> Self {
        let mut state = *self;
        if let Some(comparison) = self.comparison {
            let limit = &mut state.limits[comparison.register.index()];
            *limit = limit.behind(comparison, condition, is_taken);
        }
        state
    }

    pub(crate) fn load(&self, load: &Load) -> Value {
        let base = match load.base {
            Place::Fixed(address) => Value::Address(address),
            Place::Register(register) => self.get(register),
        };
        match (base, load.index, load.size) {
            (Value::Address(start), Some(index), size @ (1 | 2 | 4))
                if index.factor == u32::from(size) =>
            {
                let limit = self.limits[index.register.index()];
                Value::Entry {
                    start: start.wrapping_add(load.distance),
                    size,
                    is_signed: load.is_signed,
                    last: limit.extended(index.extension).checked(),
                }
            }
            (Value::Address(_) | Value::Outside, None, 8) => Value::Outside,
            _ => Value::Unknown,
        }
    }

    /// What is proven after an instruction.
    pub(crate) fn after_instruction(&self, instruction: &Instruction) -> Self {
        let comparison = self.comparison.filter(|_| instruction.keeps_comparison);
        let state = Self {
            comparison,
            ..*self
        };
        state.after(instruction.operation, instruction.changed())
    }

    /// What is proven after an operation that changes these registers. One that the operation does not
    /// explain is unknown afterwards.
    fn after(&self, operation: Operation, changed: impl Iterator<Item = Register>) -> Self {
        let (to, value) = match operation {
            Operation::Other | Operation::Compare(_) => ([None, None], Value::Unknown),
            Operation::Limited { to, .. } => ([Some(to), None], Value::Unknown),
            Operation::Form { to, address } => ([Some(to), None], Value::Address(address)),
            Operation::Copy {
                to,
                from,
                extension,
            } => ([Some(to), None], self.get(from).extended(extension)),
            Operation::Load { to, load } => ([Some(to), None], self.load(&load)),
            Operation::LoadPair { to, load } => (to, self.load(&load)),
            Operation::Move { to, from, distance } => {
                let moved = match self.get(from) {
                    Value::Address(address) => Value::Address(address.wrapping_add(distance)),
                    Value::Unknown | Value::Outside | Value::Entry { .. } | Value::Target(_) => {
                        Value::Unknown
                    }
                };
                ([Some(to), None], moved)
            }
            Operation::Sum {
                to,
                first,
                second,
                extension,
                factor,
            } => {
                let (first, second) = (self.get(first), self.get(second));
                let sum = match (first, factor) {
                    // Without a factor the two can change places.
                    (Value::Entry { .. }, 1) if extension == Extension::None => {
                        second.plus(first, 1)
                    }
                    _ => first.plus(second.extended(extension), factor),
                };
                ([Some(to), None], sum)
            }
        };
        let limit = match operation {
            Operation::Copy {
                from, extension, ..
            } => self.limits[from.index()].extended(extension),
            Operation::Limited { highest, .. } => Limit::at_most(highest),
            Operation::Load { load, .. } if !load.is_signed && load.size < 8 => {
                Limit::at_most(u64::MAX >> (64 - 8 * u32::from(load.size)))
            }
            Operation::Other
            | Operation::Compare(_)
            | Operation::Form { .. }
            | Operation::Move { .. }
            | Operation::Load { .. }
            | Operation::LoadPair { .. }
            | Operation::Sum { .. } => Limit::NONE,
        };
        let mut state = *self;
        for register in changed {
            state.set(register, Value::Unknown, Limit::NONE);
        }
        for register in to.into_iter().flatten() {
            state.set(register, value, limit);
        }
        if let Operation::Compare(comparison) = operation {
            state.comparison = Some(comparison);
        }
        state
    }

    fn set(&mut self, register: Register, value: Value, limit: Limit) {
        self.values[register.index()] = value;
        self.limits[register.index()] = limit;
        // It was about what the register held before.
        self.comparison = self
            .comparison
            .filter(|comparison| comparison.register != register);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::code::{Offset, registers};

    const START: u64 = 0x2000;
    const BASE: u64 = 0x1000;

    fn at_index(register: Register, factor: u32) -> Offset {
        Offset {
            register,
            extension: Extension::None,
            factor,
        }
    }

    /// The source of a jump after these operations.
    fn source(operations: &[Operation]) -> Option<Source> {
        let [target, start, base, argument] = registers();
        let mut state = State::at_entry([argument]);
        for operation in [
            Operation::Form {
                to: start,
                address: START,
            },
            Operation::Form {
                to: base,
                address: BASE,
            },
        ]
        .iter()
        .chain(operations)
        {
            state = state.after(*operation, std::iter::empty());
        }
        Source::of(state.get(target))
    }

    /// Each fact that is missing or different leaves the jump without a source.
    #[test]
    fn a_table_needs_every_fact() {
        let [target, start, base, argument] = registers();
        let sign = Extension::Sign32;
        let zeros = |bytes| Extension::Zero { bytes };
        // The step of the index, the size of an entry, its sign, what the sum does first, its factor.
        for (step, size, is_signed, extension, factor, is_understood) in [
            (Some(4), 4, true, Extension::None, 1, true),
            (Some(4), 4, false, sign, 1, true),
            (Some(1), 1, false, Extension::None, 4, true),
            (Some(2), 2, false, zeros(4), 4, true),
            (Some(2), 2, false, sign, 4, true),
            (Some(8), 4, true, Extension::None, 1, false),
            (Some(1), 4, true, Extension::None, 1, false),
            (None, 4, true, Extension::None, 1, false),
            (Some(4), 4, false, Extension::None, 1, false),
            (Some(4), 4, true, zeros(4), 1, false),
            (Some(4), 4, true, Extension::None, 4, false),
            (Some(4), 2, false, Extension::None, 4, false),
            (Some(2), 2, true, Extension::None, 4, false),
            (Some(2), 2, false, zeros(1), 4, false),
            (Some(1), 1, false, Extension::None, 1, false),
            (Some(8), 8, false, Extension::None, 1, false),
        ] {
            let load = Operation::Load {
                to: target,
                load: Load {
                    base: Place::Register(start),
                    index: step.map(|factor| at_index(argument, factor)),
                    distance: 8,
                    size,
                    is_signed,
                },
            };
            let sum = |first| Operation::Sum {
                to: target,
                first,
                second: target,
                extension,
                factor,
            };
            let table = is_understood.then_some(Source::Table(Table {
                start: START + 8,
                base: BASE,
                size,
                last: None,
            }));
            let facts = (step, size, is_signed, extension, factor);
            assert_eq!(source(&[load, sum(base)]), table, "{facts:?}");
            assert_eq!(source(&[load, sum(argument)]), None, "no base: {facts:?}");
            assert_eq!(source(&[load]), None, "no sum: {facts:?}");
            assert_eq!(source(&[sum(base)]), None, "no load: {facts:?}");
        }
    }

    #[test]
    fn a_pointer_from_outside_is_only_loaded_whole_and_from_a_constant_place() {
        let [target, start, _, argument] = registers();
        let load = |base, step: Option<u32>, size| Operation::Load {
            to: target,
            load: Load {
                base,
                index: step.map(|factor| at_index(argument, factor)),
                distance: 24,
                size,
                is_signed: false,
            },
        };
        let (given, formed) = (Place::Register(argument), Place::Register(start));
        let outside = Some(Source::Outside);
        assert_eq!(source(&[load(given, None, 8)]), outside);
        assert_eq!(source(&[load(Place::Fixed(START), None, 8)]), outside);
        assert_eq!(source(&[load(formed, None, 8)]), outside);
        let again = load(Place::Register(target), None, 8);
        assert_eq!(source(&[load(given, None, 8), again]), outside);
        assert_eq!(source(&[load(given, Some(8), 8)]), None, "out of a list");
        assert_eq!(source(&[load(given, None, 4)]), None, "a part");
        assert_eq!(source(&[again]), None, "from an unknown place");
        let moved = Operation::Move {
            to: target,
            from: argument,
            distance: 8,
        };
        assert_eq!(source(&[moved]), None, "calculated");
        assert_eq!(source(&[moved, again]), None, "from a calculated place");
    }

    /// The path with the check can arrive first or last.
    #[test]
    fn an_index_is_proven_only_when_every_path_checks_it() {
        let [_, start, _, index] = registers();
        let load = Load {
            base: Place::Register(start),
            index: Some(at_index(index, 4)),
            distance: 0,
            size: 4,
            is_signed: true,
        };
        let limited = |highest| {
            let state = State::UNKNOWN;
            let address = START;
            let formed = state.after(Operation::Form { to: start, address }, std::iter::empty());
            formed.after(
                Operation::Limited { to: index, highest },
                std::iter::empty(),
            )
        };
        let last = |state: State| match state.load(&load) {
            Value::Entry { last, .. } => last,
            value => panic!("{value:?}"),
        };
        let (short, long, unknown) = (limited(3), limited(5), limited(u64::MAX));
        for (one, other, expected) in [
            (short, long, Some(5)),
            (short, unknown, None),
            (short, short, Some(3)),
        ] {
            assert_eq!(last(one.or(&other)), expected);
            assert_eq!(last(other.or(&one)), expected);
            let (one, other) = (one.load(&load), other.load(&load));
            let value = |last| Value::Entry {
                start: START,
                size: 4,
                is_signed: true,
                last,
            };
            assert_eq!(one.or(other), value(expected));
            assert_eq!(other.or(one), value(expected));
        }
    }

    #[test]
    fn only_what_holds_on_both_paths_is_left() {
        let values = [
            Value::Unknown,
            Value::Address(START),
            Value::Address(BASE),
            Value::Outside,
        ];
        for first in values {
            for second in values {
                let expected = if first == second {
                    first
                } else {
                    Value::Unknown
                };
                assert_eq!(first.or(second), expected);
            }
        }
    }
}
