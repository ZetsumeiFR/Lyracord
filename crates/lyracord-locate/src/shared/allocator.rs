//! The client's allocator: the system's, behind a function that counts, behind the two that all its code
//! calls.

use std::collections::HashSet;

use lyracord_image::{Address, Function};

use super::calls::{
    callees, callers, callers_of_import, import_slots, is_called_often, takes_at_most,
};
use super::tasks::{incompatible, lost};
use crate::trace::{Lost, To, Trace, Value};
use crate::{Places, Search, Unresolved, exactly_one};

/// Layers between the system and the client's code. There are two; more than this is something else.
const MOST_LAYERS: usize = 6;

pub(super) fn locate(search: &Search<'_>) -> Result<Places, Unresolved> {
    let (malloc, aligned) = ("malloc", "posix_memalign");
    let both = &callers_of_import(search, malloc) & &callers_of_import(search, aligned);
    let system = both
        .into_iter()
        .filter(|function| calls_only(search, *function, &[malloc, aligned], None));
    let system = exactly_one("system allocation", system)?;

    let layers = layers(search, system)?;
    let (Some(allocate), Some(counted)) = (layers.last(), layers.get(1)) else {
        return Err(Unresolved::missing("calls of the system allocation"));
    };
    if layers.len() < 3 || !is_called_often(search, *allocate) {
        return Err(Unresolved::missing("allocation that the client calls"));
    }
    let counter = callees(search, *counted)
        .into_iter()
        .filter(|called| !layers.contains(called));
    let counter = exactly_one("memory counter", counter)?;

    let released = callers_of_import(search, "free")
        .into_iter()
        .filter(|function| calls_only(search, *function, &["free"], Some(counter)));
    let released = exactly_one("counted release", released)?;
    let release = callers(search, released).into_iter().filter(|function| {
        calls_only(search, *function, &[], Some(released)) && is_called_often(search, *function)
    });
    let release = exactly_one("release that the client calls", release)?;
    takes_at_most(search, *allocate, "allocate", 2)?;
    takes_at_most(search, release, "release", 3)?;
    let is_in_order = has_order(search, &layers, released, release);
    if !is_in_order.map_err(lost("an argument of the allocator"))? {
        return Err(incompatible(
            "the allocator takes its arguments in another order",
        ));
    }
    Ok(Places::default()
        .call("allocate", *allocate)
        .call("release", release))
}

/// Whether size comes before alignment in `allocate`, and address, size and alignment follow each other in
/// `release`: by where the system's functions and the counter get them from.
fn has_order(
    search: &Search<'_>,
    layers: &[Function],
    released: Function,
    release: Function,
) -> Result<bool, Lost> {
    let [system, counted, ..] = layers else {
        return Ok(false);
    };
    // `malloc(size)` and `posix_memalign(place, alignment, size)`.
    let of_malloc = argument_of_import(search, *system, "malloc", 0)?;
    let of_aligned = argument_of_import(search, *system, "posix_memalign", 2)?;
    let (Some(size), true) = (of_malloc, of_malloc == of_aligned) else {
        return Ok(false);
    };
    let mut size = size;
    for pair in layers.windows(2) {
        let to = To::Function(pair[0].start);
        let trace = Trace::new(search, pair[1]);
        let given = trace.given(to, size.into()).or_else(|lost| lost)?;
        let Some(given) = given.and_then(Value::argument) else {
            return Ok(false);
        };
        if pair[1] == *counted {
            let used = trace.own_arguments().or_else(|lost| lost)?;
            if used >> given & 1 == 0 {
                return Ok(false);
            }
        }
        size = given;
    }
    let Some(address) = argument_of_import(search, released, "free", 0)? else {
        return Ok(false);
    };
    // The only thing that the counted function does by itself with a number it was given is to take it off the
    // counter.
    let used = Trace::new(search, released).own_arguments();
    let used = used.or_else(|lost| lost)? & !(1 << address);
    let counted = (0..8_u8).filter(|place| used >> place & 1 == 1);
    let counted: Vec<_> = counted.collect();
    let [counted] = counted[..] else {
        return Ok(false);
    };
    let trace = Trace::new(search, release);
    let given = |place: u8| {
        let given = trace.given(To::Function(released.start), place.into());
        given.or_else(|lost| lost)
    };
    let is_address = given(address)? == Some(Value::of_argument(0));
    let is_size = given(counted)? == Some(Value::of_argument(1));
    Ok(size == 0 && is_address && is_size)
}

/// Which argument of this function goes to the system's, when every call gives the same.
fn argument_of_import(
    search: &Search<'_>,
    function: Function,
    name: &str,
    place: usize,
) -> Result<Option<u8>, Lost> {
    let trace = Trace::new(search, function);
    let mut found = None;
    for slot in import_slots(search.image(), name) {
        let to = To::Import(slot);
        if !trace.calls.iter().any(|call| call.to == to) {
            continue;
        }
        let given = trace.given(to, place).or_else(|lost| lost)?;
        let argument = given.and_then(Value::argument);
        if argument.is_none() || found.is_some_and(|found| Some(found) != argument) {
            return Ok(None);
        }
        found = argument;
    }
    Ok(found)
}

/// From a function to the one that calls it, for as long as only one does.
fn layers(search: &Search<'_>, system: Function) -> Result<Vec<Function>, Unresolved> {
    let mut layers = vec![system];
    let mut last = system;
    while let Ok(only) = exactly_one("", callers(search, last)) {
        if layers.len() == MOST_LAYERS || layers.contains(&only) {
            return Err(Unresolved::missing("allocation that the client calls"));
        }
        layers.push(only);
        last = only;
    }
    Ok(layers)
}

/// Whether a function calls these functions of the system and this one of the client, each at least
/// once, and nothing else.
fn calls_only(
    search: &Search<'_>,
    function: Function,
    system: &[&str],
    own: Option<Function>,
) -> bool {
    let slots: Vec<HashSet<Address>> = system
        .iter()
        .map(|name| import_slots(search.image(), name).into_iter().collect())
        .collect();
    let calls = search.image().calls_from(function.start);
    let is_system = |slots: &HashSet<Address>| {
        calls.iter().any(|call| {
            call.target.is_none() && call.slot.is_some_and(|slot| slots.contains(&slot))
        })
    };
    let own = own.map(|own| own.start);
    let calls_own = own.is_none() || calls.iter().any(|call| call.target == own);
    let is_expected = calls.iter().all(|call| match call.target {
        Some(target) => Some(target) == own,
        None => call
            .slot
            .is_some_and(|slot| slots.iter().any(|slots| slots.contains(&slot))),
    });
    calls_own && is_expected && slots.iter().all(is_system)
}
