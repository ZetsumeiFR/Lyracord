//! Registers and stack, and what an instruction does to them.

use lyracord_image::{Address, Image};

use super::stack::Stack;
use super::value::{Book, Names, Root, Value};
use crate::code::{
    self, Base, Extension, Flow, Instruction, Load, Meaning, Operation, Register, Touch,
};

/// General registers and vectors.
const REGISTERS: usize = 64;

/// What is known at one place in the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct State {
    registers: [Value; REGISTERS],
    pub(super) stack: Stack,
}

impl State {
    pub(super) fn at_entry(image: &Image) -> Self {
        let mut state = Self {
            registers: [Value::Unrelated; REGISTERS],
            stack: Stack::default(),
        };
        for (number, register) in (0..).zip(code::arguments(image)) {
            state.set(register, Value::of_argument(number));
        }
        for (number, register) in (0..).zip(code::fractions()) {
            state.set(register, Value::of(Root::Fraction(number)));
        }
        if let Some(register) = code::large_result(image) {
            state.set(register, Value::of(Root::LargeResult));
        }
        state.set(code::stack(image), Value::STACK);
        state
    }

    pub(super) fn get(&self, register: Register) -> Value {
        self.registers[register.index()]
    }

    pub(super) fn set(&mut self, register: Register, value: Value) {
        self.registers[register.index()] = value;
    }

    pub(super) fn join(&mut self, book: &mut Book, other: &Self) {
        for (value, other) in self.registers.iter_mut().zip(other.registers) {
            *value = book.join(*value, other);
        }
        self.stack.join(book, &other.stack);
    }

    /// The address of an access, and whether it is exact.
    pub(super) fn address(&self, touch: &Touch) -> Value {
        let base = match touch.base {
            Base::Fixed(address) => Value::Number(address),
            Base::Register(register) => self.get(register),
            Base::Thread => return Value::Unrelated,
        };
        base.plus(touch.distance.unwrap_or(0))
    }

    /// The names of all that the instruction makes its results of, in registers and in memory.
    pub(super) fn inputs(&self, book: &mut Book, image: &Image, flow: &Flow) -> Names {
        let mut names = self.names(book, flow.data.iter());
        for touch in flow.touches.iter().flatten().filter(|touch| touch.is_read) {
            let content = self.content(book, image, touch);
            names = names.and(book.of(content));
        }
        names
    }

    pub(super) fn names(
        &self,
        book: &mut Book,
        registers: impl Iterator<Item = Register>,
    ) -> Names {
        registers.fold(Names::NONE, |all, register| {
            all.and(book.of(self.get(register)))
        })
    }

    /// The names of an address: either of two registers that are added can be the one that leads there.
    fn names_of_address(&self, book: &mut Book, touch: &Touch) -> Names {
        let index = self.names(book, touch.index.into_iter());
        let address = self.address(touch);
        book.of(address).and(index)
    }

    /// What is at a place. Exact only for eight bytes at an exact address.
    fn content(&self, book: &mut Book, image: &Image, touch: &Touch) -> Value {
        let address = self.address(touch);
        if let (Some(at), Some(_)) = (address.on_stack(), touch.distance) {
            return self.stack.load(book, at, touch.size);
        }
        let names = self.names_of_address(book, touch);
        if book.has_stack(names) {
            let behind = book.behind(names);
            return self.stack.all(book).and(behind).value();
        }
        if touch.distance.is_none() {
            return book.behind(names).value();
        }
        if touch.size == 8 {
            return book.load(image, address);
        }
        // All whole addresses that it covers, if only in part: one behind the other from where it starts, and those
        // at multiples of eight.
        let (base, distance) = address.split();
        let end = distance.wrapping_add(touch.size.into());
        let first = distance & !7;
        let count = end.wrapping_sub(first).div_ceil(8);
        let aligned = (0..count).map(|part| first.wrapping_add(part * 8));
        let following =
            (0..touch.size.div_ceil(8)).map(|part| distance.wrapping_add(u64::from(part) * 8));
        let places: Vec<_> = aligned.chain(following).collect();
        let names = places.into_iter().fold(Names::NONE, |names, place| {
            let value = book.load(image, base.plus(place));
            names.and(book.of(value))
        });
        names.value()
    }

    /// `address` and its names are from before the instruction, and so is the value.
    fn store(
        &mut self,
        book: &mut Book,
        touch: &Touch,
        (address, of_address): (Value, Names),
        value: Value,
    ) {
        if let (Some(at), Some(_)) = (address.on_stack(), touch.distance) {
            return self.stack.store(book, at, touch.size, value);
        }
        let names = book.of(value);
        if book.has_stack(of_address) {
            self.stack.store_anywhere(book, names);
        } else if book.has_stack(names) {
            self.stack.is_kept = true;
        }
    }

    /// What is known behind an instruction, whose [`Flow`] this is.
    pub(super) fn after(
        &self,
        book: &mut Book,
        image: &Image,
        instruction: &Instruction,
        flow: &Flow,
    ) -> Self {
        let mut after = self.clone();
        let inputs = self.inputs(book, image, flow);
        for (place, touch) in flow.touches.iter().flatten().enumerate() {
            if !touch.is_written {
                continue;
            }
            let address = self.address(touch);
            let names = self.names_of_address(book, touch);
            match flow.meaning {
                Meaning::Store(registers) if place == 0 => {
                    let count = usize::try_from(touch.size / 8).unwrap_or(0);
                    for (part, register) in (0_u8..).zip(registers).take(count) {
                        let value = register.map_or(Value::Unrelated, |one| self.get(one));
                        let one = Touch { size: 8, ..*touch };
                        let address = address.plus(u64::from(part) * 8);
                        after.store(book, &one, (address, names), value);
                    }
                }
                _ => after.store(book, touch, (address, names), inputs.value()),
            }
        }
        for register in flow.written.iter() {
            after.set(register, inputs.value());
        }
        for register in flow.partly.iter() {
            let rest = book.of(self.get(register));
            after.set(register, inputs.and(rest).value());
        }
        match flow.meaning {
            Meaning::Other | Meaning::Store(_) => {}
            Meaning::Number { to, number } => after.set(to, Value::Number(number)),
            Meaning::Add { to, from, distance } => after.set(to, self.get(from).plus(distance)),
            Meaning::Load(registers) => {
                if let Some(touch) = &flow.touches[0] {
                    for (part, register) in (0_u8..).zip(registers) {
                        let Some(register) = register else { continue };
                        let one = Touch {
                            distance: touch
                                .distance
                                .map(|distance| distance.wrapping_add(u64::from(part) * 8)),
                            size: 8,
                            ..*touch
                        };
                        after.set(register, self.content(book, image, &one));
                    }
                }
            }
        }
        after.choose(self, image, instruction);
        if let Some((register, distance)) = flow.moved {
            // Something that was loaded into the register counts more.
            let is_loaded =
                matches!(flow.meaning, Meaning::Load(to) if to.contains(&Some(register)));
            if !is_loaded {
                after.set(register, self.get(register).plus(distance));
            }
        }
        after
    }

    /// What a called function leaves, and what it can have done to the stack.
    pub(super) fn after_call(&mut self, book: &mut Book, image: &Image, at: u64) {
        let taken = code::arguments(image).chain(code::fractions());
        let taken = taken.chain(code::large_result(image));
        let given = self.names(book, taken);
        let put = book.of(Value::of(Root::Put(at)));
        if book.has_stack(given) {
            self.stack.given = self.stack.given.and(put);
        }
        if self.stack.is_known_to_others() {
            self.stack.store_anywhere(book, put);
        }
        if let Some(pointer) = self.get(code::stack(image)).on_stack() {
            // Below is the place of the other function.
            self.stack.forget_below(pointer);
        }
        for register in code::changed_by_call(image) {
            self.set(register, Value::Left);
        }
        let [first, second] = code::results(image);
        self.set(first, Value::of(Root::Result(at)));
        self.set(second, Value::of(Root::Second(at)));
    }

    /// What the system's function for a thread's own variable leaves on macOS: all but its result stays.
    pub(super) fn after_own_variable(&mut self, image: &Image, at: u64) {
        let [result, _] = code::results(image);
        self.set(result, Value::of(Root::Result(at)));
    }

    /// Calculations with numbers alone, which is how a choice is made, and parts of a value.
    fn choose(&mut self, before: &Self, image: &Image, instruction: &Instruction) {
        match instruction.operation {
            Operation::Copy {
                to,
                from,
                extension,
            } => {
                let value = before.get(from);
                self.set(to, extended(value, extension));
            }
            Operation::Load { to, load } if load.index.is_some() => {
                if let Some(number) = before.chosen(image, &load) {
                    self.set(to, Value::Number(number));
                }
            }
            // Half a place still has its name, as long as it is not on the stack.
            Operation::Load { to, load } if load.size == 4 && !load.is_signed => {
                let code::Place::Register(base) = load.base else {
                    return;
                };
                let address = before.get(base).plus(load.distance);
                if address.has_field() && address.on_stack().is_none() {
                    self.set(to, address.field(0));
                }
            }
            Operation::Sum {
                to,
                first,
                second,
                extension,
                factor,
            } => {
                let second = extended(before.get(second), extension);
                if let (Value::Number(first), Value::Number(second)) = (before.get(first), second) {
                    let second = second.wrapping_mul(factor.into());
                    self.set(to, Value::Number(first.wrapping_add(second)));
                }
            }
            Operation::Other
            | Operation::Limited { .. }
            | Operation::Compare(_)
            | Operation::Form { .. }
            | Operation::Move { .. }
            | Operation::Load { .. }
            | Operation::LoadPair { .. } => {}
        }
    }

    /// A number out of a table in the program.
    fn chosen(&self, image: &Image, load: &Load) -> Option<u64> {
        let index = load.index?;
        let code::Place::Register(base) = load.base else {
            return None;
        };
        let at = extended(self.get(index.register), index.extension);
        let (Value::Number(table), Value::Number(at)) = (self.get(base), at) else {
            return None;
        };
        let at = at
            .wrapping_mul(index.factor.into())
            .wrapping_add(load.distance);
        let bytes = image.bytes(Address(table.wrapping_add(at)), load.size.into())?;
        let mut word = [0; 8];
        word[..bytes.len()].copy_from_slice(bytes);
        let number = u64::from_le_bytes(word);
        match (load.is_signed, load.size) {
            (false, _) => Some(number),
            (true, 4) => Some(i64::from(number as i32).cast_unsigned()),
            (true, _) => None,
        }
    }
}

fn extended(value: Value, extension: Extension) -> Value {
    let Value::Number(number) = value else {
        // A part still tells which value it is from. Nothing exact uses a part as an address.
        return value;
    };
    Value::Number(match extension {
        Extension::None => number,
        Extension::Sign32 => i64::from(number as i32).cast_unsigned(),
        Extension::Zero { bytes } => number & u64::MAX >> (64 - 8 * u32::from(bytes)),
    })
}
