//! What a [`Trace`] keeps of each instruction, once the state before it is known.

use super::Follower;
use crate::code::{self, Instruction};
use crate::trace::followed::Why;
use crate::trace::state::State;
use crate::trace::value::{Book, Value};
use crate::trace::{Access, Called, Place, Stored, To, Trace};

impl Follower<'_, '_> {
    pub(super) fn note(&mut self, trace: &mut Trace, instruction: Instruction, state: &State) {
        let at = instruction.address;
        let Some(ways) = self.ways(&instruction, state) else {
            return;
        };
        let image = self.image();
        if let Some(to) = ways.call {
            self.note_call(trace, at, to, state);
        }
        if ways.is_chosen {
            trace.chosen.extend(&ways.next);
        }
        if ways.returns {
            trace.returns.insert(at);
            if ways.call.is_none() {
                trace
                    .returned
                    .push((at, code::results(image).map(|one| state.get(one))));
            }
        }
        trace.next.insert(at, ways.next.into_iter().collect());
        let Some(flow) = instruction.flow else {
            return;
        };
        for (place, touch) in flow.touches.iter().flatten().enumerate() {
            let address = state.address(touch);
            if let (Some(on_stack), Some(_)) = (address.on_stack(), touch.distance) {
                // What the caller has put there for this function.
                let arguments = code::stack_arguments(image);
                let has_more = on_stack.saturating_add(touch.size.into()) > arguments;
                trace.takes_from_stack |= has_more && touch.is_read;
                continue;
            }
            let (base, before) = address.split();
            // With an index either part can be the address.
            let others = state.names(&mut self.book, touch.index.into_iter());
            let blurred = match base {
                Value::Mixed(names) => names.and(others),
                _ => others,
            };
            trace.blurred.push((at, Why::Address, blurred));
            if touch.is_read && state.stack.is_known_to_others() && base.is_made_by_call() {
                let all = state.stack.all(&mut self.book);
                trace.blurred.push((at, Why::Stack, all));
            }
            if matches!(base, Value::Of(..)) {
                trace.accesses.push(Access {
                    at,
                    base,
                    distance: touch.distance.map(|_| before),
                    size: touch.size,
                    is_written: touch.is_written,
                });
            }
            if touch.is_written {
                self.note_store(trace, at, &flow, place, state);
            }
        }
        if !flow.is_copy() {
            let names = state.names(&mut self.book, flow.read.iter());
            trace.used |= self.book.arguments(names);
            trace.uses_anything |= Book::is_full(names);
        }
    }

    /// What goes to memory that is not the stack.
    fn note_store(
        &mut self,
        trace: &mut Trace,
        at: u64,
        flow: &code::Flow,
        place: usize,
        state: &State,
    ) {
        let image = self.image();
        if let (code::Meaning::Store(registers), 0) = (flow.meaning, place) {
            let values = registers.into_iter().flatten().map(|one| state.get(one));
            trace
                .stored
                .extend(values.map(|value| Stored { at, value }));
            return;
        }
        let names = state.inputs(&mut self.book, image, flow);
        trace.blurred.push((at, Why::Memory, names));
    }

    fn note_call(&mut self, trace: &mut Trace, at: u64, to: To, state: &State) {
        let image = self.image();
        let mut arguments = [Value::Unrelated; 8];
        for (argument, register) in arguments.iter_mut().zip(code::arguments(image)) {
            *argument = state.get(register);
        }
        let mut fractions = [Value::Unrelated; 8];
        for (fraction, register) in fractions.iter_mut().zip(code::fractions()) {
            *fraction = state.get(register);
        }
        // Arguments go on the stack only when all registers for them are taken.
        let count = code::arguments(image).count();
        let has_more = !arguments[..count].contains(&Value::Left);
        let pointer = state.get(code::stack(image)).on_stack();
        trace.calls.push(Called {
            at,
            to,
            arguments,
            fractions,
            large_result: code::large_result(image).map_or(Value::Left, |one| state.get(one)),
            stack: Place {
                pointer: pointer.filter(|_| has_more),
                is_kept: state.stack.is_kept,
                given: state.stack.given,
                places: state.stack.places().collect(),
                anywhere: state.stack.anywhere(),
            },
        });
    }
}
