//! Other ways to a value than the value itself: what holds it, and a function that only gives it back.

use super::followed::{Followed, Lost, Why};
use super::{Called, To, Trace, Value};
use crate::Search;

impl Trace {
    /// An error unless the value can only be reached through this holder by the function itself: the holder goes
    /// nowhere but to calls that leave the value alone.
    pub(super) fn prove_kept(
        &self,
        search: &Search<'_>,
        value: Value,
        holder: Value,
        known: &[u64],
        depth: usize,
    ) -> Result<(), Lost> {
        let uses = self.find_own_uses(search, holder, None, depth)?;
        let lost = |at, why| Err(Lost { at, why });
        // It can be read again from there under another name.
        if let Some(stored) = uses.stored.first() {
            return lost(stored.at, Why::Memory);
        }
        // Whoever called this function has what it was given already, but not what it got from others.
        if let (true, Some(at)) = (holder.is_made_by_call(), uses.returned.first()) {
            return lost(*at, Why::HandedOn);
        }
        for (call, place, added) in &uses.given {
            if known.contains(&call.at) {
                continue;
            }
            let target = match call.to {
                To::Function(target) => search.image().function_at(target),
                To::Import(_) | To::Method(_) | To::Unknown => None,
            };
            let (Some(target), Some(depth)) = (target, depth.checked_sub(1)) else {
                return lost(call.at, Why::Holder);
            };
            let inside = value.behind(holder, Value::in_place(*place), *added);
            let trace = Trace::new(search, target);
            let uses = trace.find_uses(search, inside, None, &[], depth);
            // What comes back has another name here.
            let comes_back = |holder| {
                let uses = trace.find_own_uses(search, holder, None, depth);
                !uses.is_ok_and(|uses| uses.returned.is_empty())
            };
            if !uses.is_ok_and(|uses| uses.is_empty()) || inside.ways().into_iter().any(comes_back)
            {
                return lost(call.at, Why::Holder);
            }
        }
        Ok(())
    }

    /// Whether a function that does nothing else with an argument gives it back, and this one goes on with that. It
    /// has another name then.
    pub(super) fn gets_back(
        &self,
        search: &Search<'_>,
        call: &Called,
        place: u8,
        depth: usize,
    ) -> bool {
        let Some(depth) = depth.checked_sub(1) else {
            return true;
        };
        let given_back = gives_back(search, call.to, place, depth);
        let mut results = given_back.into_iter().zip(Value::results_of(call.at));
        results.any(|(is_given_back, result)| {
            let uses = || self.find_own_uses(search, result, None, depth);
            // What the last call returns, this function returns.
            is_given_back
                && (self.returns.contains(&call.at) || !uses().is_ok_and(|uses| uses.is_empty()))
        })
    }
}

/// In which of its two results a function can give back what it gets in this place.
fn gives_back(search: &Search<'_>, to: To, place: u8, depth: usize) -> [bool; 2] {
    let target = match to {
        To::Function(target) => search.image().function_at(target),
        // Those of the system that are known to leave an argument alone do not know it.
        To::Import(_) => return [false; 2],
        To::Method(_) | To::Unknown => None,
    };
    let (Some(target), Some(depth)) = (target, depth.checked_sub(1)) else {
        return [true; 2];
    };
    let trace = Trace::new(search, target);
    if let Followed::Lost(_) = trace.is_whole() {
        return [true; 2];
    }
    let mut found = [false; 2];
    // Others can give it back to this function first.
    let mut names = vec![Value::in_place(place)];
    let mut known = 0;
    while let Some(name) = names.get(known).copied() {
        known += 1;
        let is_it = |one: Value| match one {
            Value::Mixed(names) => trace.can_be(search, names, name),
            _ => one.split().0 == name,
        };
        for (_, results) in &trace.returned {
            for (found, result) in found.iter_mut().zip(results) {
                *found |= is_it(*result);
            }
        }
        for call in &trace.calls {
            for (place, _) in call.values().filter(|(_, argument)| is_it(*argument)) {
                let inner = gives_back(search, call.to, place, depth);
                if trace.returns.contains(&call.at) {
                    found = [found[0] | inner[0], found[1] | inner[1]];
                }
                let results = inner.into_iter().zip(Value::results_of(call.at));
                for (_, result) in results.filter(|(is_given_back, _)| *is_given_back) {
                    if !names.contains(&result) {
                        names.push(result);
                    }
                }
            }
        }
    }
    found
}
