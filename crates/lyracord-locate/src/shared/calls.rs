//! Questions about the call graph that the shared locators ask.

use std::collections::HashSet;

use lyracord_image::{Address, Function, Image, Reference, ReferenceKind};

use super::tasks::lost;
pub(super) use crate::trace::import_slots;
use crate::trace::{arguments_used, import_name};
use crate::{Search, Unresolved};

/// From how many places a function is called at least that the whole client uses. Those looked for have
/// between 3000 and 70000; what looks like them, fewer than 100.
const OFTEN: usize = 1000;

pub(super) fn is_called_often(search: &Search<'_>, function: Function) -> bool {
    search.index().calls_to(function.start).len() >= OFTEN
}

fn functions(image: &Image, calls: &[Reference]) -> HashSet<Function> {
    calls
        .iter()
        .filter_map(|call| image.function_at(call.source))
        .collect()
}

/// The functions that call this one.
pub(super) fn callers(search: &Search<'_>, function: Function) -> HashSet<Function> {
    functions(search.image(), &search.index().calls_to(function.start))
}

/// The functions that call one of the system by its name in C.
pub(super) fn callers_of_import(search: &Search<'_>, name: &str) -> HashSet<Function> {
    let calls = search
        .index()
        .calls_to_import(&import_name(search.image(), name));
    functions(search.image(), &calls)
}

/// The client's own functions that this one calls.
pub(super) fn callees(search: &Search<'_>, function: Function) -> HashSet<Function> {
    let image = search.image();
    image
        .calls_from(function.start)
        .iter()
        .filter_map(|call| {
            let target = call.target?;
            image
                .function_at(target)
                .filter(|called| called.start == target)
        })
        .collect()
}

/// Refuses a function that uses more arguments than Lyracord knows of: a hook would lose them, and a call would
/// not give them.
pub(super) fn takes_at_most(
    search: &Search<'_>,
    function: Function,
    name: &str,
    count: u32,
) -> Result<(), Unresolved> {
    let what = format!("an argument of `{name}`");
    let arguments = arguments_used(search, function).or_else(lost(&what))?;
    if arguments.count > count {
        return Err(Unresolved::incompatible(format!(
            "`{name}` takes {} arguments instead of {count}",
            arguments.count
        )));
    }
    if arguments.takes_fractions || arguments.takes_large_result || arguments.takes_from_stack {
        return Err(Unresolved::incompatible(format!(
            "`{name}` takes arguments of another kind"
        )));
    }
    Ok(())
}

/// The functions whose code uses an address.
pub(super) fn users(search: &Search<'_>, address: Address) -> HashSet<Function> {
    let uses = search.index().references_to(address);
    let uses = uses
        .iter()
        .filter(|found| !matches!(found.kind, ReferenceKind::Call | ReferenceKind::Jump));
    uses.filter_map(|found| search.image().function_at(found.source))
        .collect()
}
