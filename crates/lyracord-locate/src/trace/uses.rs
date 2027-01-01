//! Everything that becomes of a value.

use std::collections::BTreeSet;

use super::arguments::{is_unused, takes_from_stack};
use super::followed::{Followed, Lost, Why, followed};
use super::value::Names;
use super::{Access, Called, Stored, To, Trace, Value};
use crate::Search;

/// Calls inside calls that are followed to learn what they read on the stack of their caller.
const DEPTH: usize = 6;

/// All that a function does with a value itself. What it does with something that it read from behind the value is the
/// business of that value: ask for its [`Value::field`].
#[derive(Debug, Default)]
pub(crate) struct Uses<'trace> {
    /// The memory behind it.
    pub(crate) accesses: Vec<Access>,
    /// Calls that get it, in which place, and what was added to it.
    pub(crate) given: Vec<(&'trace Called, u8, u64)>,
    /// Where it goes into memory that is not the stack.
    pub(crate) stored: Vec<Stored>,
    /// Where the function ends with it in the place of a result.
    pub(crate) returned: Vec<u64>,
}

impl Uses<'_> {
    /// Whether nothing at all is done with it.
    pub(crate) fn is_empty(&self) -> bool {
        self.accesses.is_empty()
            && self.given.is_empty()
            && self.stored.is_empty()
            && self.returned.is_empty()
    }
}

impl Trace {
    /// Everything that the function does with this value. Calls whose code shows that they do not take it do not
    /// count, even if it still lies in a register for arguments.
    ///
    /// The answer covers whatever holds the value: each address that leads to it. A call that gets one of those is followed
    /// with it, and when it does anything to the value there, or cannot be followed, the value is lost.
    pub(crate) fn uses_of(&self, search: &Search<'_>, value: Value) -> Followed<Uses<'_>> {
        self.uses_besides(search, value, &[])
    }

    /// The same, when these calls may get what holds the value, because the caller knows what they do with it.
    pub(crate) fn uses_besides(
        &self,
        search: &Search<'_>,
        value: Value,
        known: &[u64],
    ) -> Followed<Uses<'_>> {
        self.find_uses(search, value, None, known, DEPTH).into()
    }

    /// The same for everything that can follow an instruction.
    pub(crate) fn uses_after(
        &self,
        search: &Search<'_>,
        address: u64,
        value: Value,
    ) -> Followed<Uses<'_>> {
        self.find_uses(search, value, Some(&self.after(address)), &[], DEPTH)
            .into()
    }

    pub(super) fn find_uses(
        &self,
        search: &Search<'_>,
        value: Value,
        among: Option<&BTreeSet<u64>>,
        known: &[u64],
        depth: usize,
    ) -> Result<Uses<'_>, Lost> {
        for holder in value.ways() {
            self.prove_kept(search, value, holder, known, depth)?;
        }
        // Every function can get at a variable of the program.
        let mut others = self.calls.iter().filter(|call| !known.contains(&call.at));
        if let (true, Some(call)) = (value.is_in_program(), others.next()) {
            return Err(Lost {
                at: call.at,
                why: Why::Holder,
            });
        }
        self.find_own_uses(search, value, among, depth)
    }

    /// What is done with the value itself, whoever else can get at it.
    pub(super) fn find_own_uses(
        &self,
        search: &Search<'_>,
        value: Value,
        among: Option<&BTreeSet<u64>>,
        depth: usize,
    ) -> Result<Uses<'_>, Lost> {
        followed(self.is_whole())?;
        let is_asked = |at: u64| among.is_none_or(|among| among.contains(&at));
        for (at, why, names) in &self.blurred {
            if is_asked(*at) && self.can_be(search, *names, value) {
                return Err(Lost { at: *at, why: *why });
            }
        }
        let mut uses = Uses::default();
        for access in self.accesses.iter().filter(|access| is_asked(access.at)) {
            if access.base == value {
                uses.accesses.push(*access);
            }
        }
        for stored in self.stored.iter().filter(|stored| is_asked(stored.at)) {
            if self
                .is_value(search, stored.value, value, stored.at, Why::Memory)?
                .is_some()
            {
                uses.stored.push(*stored);
            }
        }
        for (at, results) in self.returned.iter().filter(|(at, _)| is_asked(*at)) {
            let can_be = |result: &Value| match result {
                // Where paths meet, it is only perhaps returned. That counts too.
                Value::Mixed(names) => self.can_be(search, *names, value),
                _ => result.split().0 == value,
            };
            if results.iter().any(can_be) {
                uses.returned.push(*at);
            }
        }
        for call in self.calls.iter().filter(|call| is_asked(call.at)) {
            self.uses_in(search, call, value, depth, &mut uses)?;
        }
        Ok(uses)
    }

    /// Whether the value can be among what something was made from.
    pub(super) fn can_be(&self, search: &Search<'_>, names: Names, value: Value) -> bool {
        self.can_be_apart_from(search, names, value, &mut BTreeSet::new())
    }

    fn can_be_apart_from(
        &self,
        search: &Search<'_>,
        names: Names,
        value: Value,
        known: &mut BTreeSet<u64>,
    ) -> bool {
        if self.book.can_be(names, value) {
            return true;
        }
        // What a call put on the stack is one of those that it was given.
        let calls: Vec<_> = self
            .book
            .calls(names)
            .filter(|call| known.insert(*call))
            .collect();
        let mut calls = self.calls.iter().filter(|call| calls.contains(&call.at));
        calls.any(|call| {
            call.values().any(|(place, argument)| {
                let is_it = match argument {
                    Value::Mixed(names) => self.can_be_apart_from(search, names, value, known),
                    _ => argument.split().0 == value,
                };
                is_it && !is_unused(search, call.to, place)
            })
        })
    }

    /// What was added when something exactly is the value. An error when it only can be.
    fn is_value(
        &self,
        search: &Search<'_>,
        one: Value,
        value: Value,
        at: u64,
        why: Why,
    ) -> Result<Option<u64>, Lost> {
        let (base, added) = one.split();
        match one {
            Value::Mixed(names) if self.can_be(search, names, value) => Err(Lost { at, why }),
            _ => Ok((base == value).then_some(added)),
        }
    }

    fn uses_in<'trace>(
        &self,
        search: &Search<'_>,
        call: &'trace Called,
        value: Value,
        depth: usize,
        uses: &mut Uses<'trace>,
    ) -> Result<(), Lost> {
        for (place, argument) in call.values() {
            let is_it = self.is_value(search, argument, value, call.at, Why::HandedOn);
            if is_it == Ok(None)
                || is_unused(search, call.to, place) && !self.gets_back(search, call, place, depth)
            {
                continue;
            }
            if let Some(added) = is_it? {
                uses.given.push((call, place, added));
            }
        }
        self.is_hidden_on_stack(search, call, value, depth)
    }

    /// An error when the function that is called can find the value on the stack.
    fn is_hidden_on_stack(
        &self,
        search: &Search<'_>,
        call: &Called,
        value: Value,
        depth: usize,
    ) -> Result<(), Lost> {
        let lost = |why| Lost { at: call.at, why };
        let stack = &call.stack;
        let can_be = |one: Value| match one {
            Value::Mixed(names) => self.can_be(search, names, value),
            _ => one.split().0 == value,
        };
        let holds: Vec<_> = stack
            .places
            .iter()
            .filter(|(_, _, content)| can_be(*content))
            .map(|(at, size, _)| *at..at.saturating_add((*size).into()))
            .collect();
        let is_anywhere = self.can_be(search, stack.anywhere, value);
        if holds.is_empty() && !is_anywhere {
            return Ok(());
        }
        let addresses = self.stack_addresses(search, call);
        let gets_more = stack.pointer.is_some()
            && match takes_from_stack(search, call.to, depth) {
                Followed::Whole(takes) => takes,
                // Then it counts as one that does.
                Followed::Lost(_) => true,
            };
        if stack.is_kept || is_anywhere && !addresses.is_empty() || gets_more {
            return Err(lost(Why::Stack));
        }
        // Whoever has got an address before may still have it, unless its code shows that it does not keep it.
        for before in self.book.calls(stack.given) {
            for before in self.calls.iter().filter(|call| call.at == before) {
                self.reached_by(search, before, depth)?;
            }
        }
        for (start, end) in self.reached_by(search, call, depth)? {
            if holds
                .iter()
                .any(|held| held.start < end && start < held.end)
            {
                return Err(lost(Why::Stack));
            }
        }
        Ok(())
    }

    /// The places for arguments in which a call gets an address on the stack, and the address when it is exact.
    fn stack_addresses(&self, search: &Search<'_>, call: &Called) -> Vec<(u8, Option<i64>)> {
        let addresses = call.values().filter(|(_, argument)| match argument {
            Value::Mixed(names) => self.book.has_stack(*names),
            _ => argument.on_stack().is_some(),
        });
        addresses
            .filter(|(place, _)| !is_unused(search, call.to, *place))
            .map(|(place, argument)| (place, argument.on_stack()))
            .collect()
    }

    /// Where on the stack a call gets to with the addresses that it is given. An error when that is not known, or
    /// when it may keep one.
    fn reached_by(
        &self,
        search: &Search<'_>,
        call: &Called,
        depth: usize,
    ) -> Result<Vec<(i64, i64)>, Lost> {
        let lost = Lost {
            at: call.at,
            why: Why::Stack,
        };
        let mut all = Vec::new();
        for (place, address) in self.stack_addresses(search, call) {
            let (Some(address), To::Function(target), Some(depth)) =
                (address, call.to, depth.checked_sub(1))
            else {
                return Err(lost);
            };
            let target = search.image().function_at(target).ok_or(lost)?;
            for (distance, size) in reached(search, target, place, depth)? {
                let start = address.saturating_add(distance);
                all.push((start, start.saturating_add(size.into())));
            }
        }
        Ok(all)
    }
}

/// The places behind an argument that a function touches, or has touched. An error when it may keep the address.
fn reached(
    search: &Search<'_>,
    function: lyracord_image::Function,
    place: u8,
    depth: usize,
) -> Result<Vec<(i64, u32)>, Lost> {
    let trace = Trace::new(search, function);
    let uses = trace.find_uses(search, Value::in_place(place), None, &[], depth)?;
    let lost = |at, why| Lost { at, why };
    if let Some(stored) = uses.stored.first() {
        return Err(lost(stored.at, Why::Memory));
    }
    if let Some(at) = uses.returned.first() {
        return Err(lost(*at, Why::HandedOn));
    }
    let mut places = Vec::new();
    for access in &uses.accesses {
        let distance = access.distance.ok_or(lost(access.at, Why::Address))?;
        places.push((distance.cast_signed(), access.size));
    }
    for (call, place, added) in &uses.given {
        let (To::Function(target), Some(depth)) = (call.to, depth.checked_sub(1)) else {
            return Err(lost(call.at, Why::Stack));
        };
        let target = search.image().function_at(target);
        let target = target.ok_or(lost(call.at, Why::Code))?;
        let inner = reached(search, target, *place, depth)?.into_iter();
        places.extend(inner.map(|(at, size)| (at.saturating_add(added.cast_signed()), size)));
    }
    Ok(places)
}
