//! How work reaches the thread of the interface.
//!
//! On both systems GPUI has a table of methods for its dispatcher, in the same order. The method for work in
//! the background is known by a text, and the one behind it takes work for the interface.

use lyracord_image::{Address, Architecture, Function};

use super::calls::{callees, callers, import_slots, takes_at_most, users};
use super::tasks::{drop_step, handler, incompatible, lost, prove_handler, prove_untouched};
use crate::trace::{Called, To, Trace, Value};
use crate::{Places, Search, Unresolved, exactly_one};

/// Distance from the start of a table of methods to the method for work in the background: the end of
/// the object, its size and alignment, and one other method come before.
const BACKGROUND: u64 = 4 * 8;

/// The size of the object and its alignment, in the same table.
const SIZE: u64 = 8;
const ALIGNMENT: u64 = 2 * 8;

/// What a shared object starts with: two counts. A larger alignment would leave a gap behind them.
const COUNTS: u64 = 16;

/// The urgency that Lyracord gives its work, the client's "normal".
const NORMAL: u64 = 2;

pub(super) fn locate(search: &Search<'_>) -> Result<Places, Unresolved> {
    match search.image().architecture() {
        Architecture::X86_64 => locate_on_linux(search),
        Architecture::Arm64 => locate_on_macos(search),
    }
}

/// The function that takes work for the interface, the one for the background, and where the table with
/// both starts.
struct Methods {
    table: Address,
    background: Function,
    interface: Function,
}

fn methods(
    search: &Search<'_>,
    backgrounds: impl IntoIterator<Item = Function>,
) -> Result<Methods, Unresolved> {
    let image = search.image();
    let slots = backgrounds.into_iter().flat_map(|function| {
        let slots = image.pointer_slots(function.start);
        slots.into_iter().map(move |slot| (slot, function))
    });
    let (slot, background) = exactly_one("method for background work", slots)?;
    let interface = image
        .pointer_at(Address(slot.0 + 8))
        .and_then(|target| {
            let function = image.function_at(target)?;
            (function.start == target && function != background).then_some(function)
        })
        .ok_or_else(|| Unresolved::missing("method for interface work"))?;
    Ok(Methods {
        table: Address(slot.0 - BACKGROUND),
        background,
        interface,
    })
}

/// A number of the table that describes the object.
fn number(search: &Search<'_>, address: Address) -> Option<u64> {
    let bytes = search.image().bytes(address, 8)?;
    Some(u64::from_le_bytes(bytes.try_into().ok()?))
}

/// Size and alignment of the dispatcher, which has to follow its counts directly.
fn prove_object(search: &Search<'_>, table: Address) -> Result<(u64, u64), Unresolved> {
    let of = |place| number(search, Address(table.0 + place));
    match (of(SIZE), of(ALIGNMENT)) {
        (Some(size), Some(alignment)) if (1..=COUNTS).contains(&alignment) => Ok((size, alignment)),
        _ => Err(incompatible(
            "the client's dispatcher is aligned in another way",
        )),
    }
}

/// The system's queue for the main thread, which the client's own method is only the proof for.
fn locate_on_macos(search: &Search<'_>) -> Result<Places, Unresolved> {
    let image = search.image();
    let text = image.find("RealtimeAudio priority should use spawn_realtime, not dispatch");
    let text = exactly_one("text of the background method", text)?;
    let Methods {
        table, interface, ..
    } = methods(search, users(search, text))?;
    let trace = Trace::new(search, interface);
    let is_import = |slot: Address, name| import_slots(image, name).contains(&slot);
    // The queue, the task, and the function that the system calls with it.
    let handlers = trace.calls.iter().filter_map(|call| {
        let To::Import(function) = call.to else {
            return None;
        };
        let [queue, task, Value::Number(handler), ..] = call.arguments else {
            return None;
        };
        let is_known = is_import(function, "dispatch_async_f")
            && is_import(queue.slot()?, "_dispatch_main_q")
            && task == Value::of_argument(1);
        is_known.then(|| image.function_at(Address(handler)))?
    });
    let handlers: Vec<_> = handlers.collect();
    let [handler] = handlers[..] else {
        return Err(incompatible(
            "the client does not send interface work to the system's main queue",
        ));
    };
    prove_object(search, table)?;
    // The system's queue, which looks into nothing.
    let is_queue = |call: &Called, place| {
        let To::Import(function) = call.to else {
            return false;
        };
        place == 1 && is_import(function, "dispatch_async_f")
    };
    prove_untouched(search, interface, &trace, 1, &is_queue)?;
    drop_step(search, handler)?;
    prove_handler(search, handler)?;
    Ok(Places::default().call("post", interface))
}

/// The dispatcher is an object, so its method needs the object: the place where the client hands it over
/// for the first time.
fn locate_on_linux(search: &Search<'_>) -> Result<Places, Unresolved> {
    let image = search.image();
    let text = image.find("blocking sender returned without value");
    let text = exactly_one("text of the background method", text)?;
    // The text is used in a part that only ends the program, or in the method itself.
    let ends = users(search, text);
    let backgrounds = ends
        .iter()
        .flat_map(|end| callers(search, *end))
        .chain(ends.iter().copied());
    let Methods {
        table,
        background,
        interface,
    } = methods(search, backgrounds)?;
    takes_at_most(search, interface, "post", 3)?;
    let add = prove_post(search, background, interface)?;
    prove_handler(search, handler(search, drop_step(search, add)?)?)?;

    let object = prove_object(search, table)?;
    let platform = exactly_one("construction of the dispatcher", users(search, table))?;
    let hand_over = hand_over(search, platform, table, object)?;
    takes_at_most(search, hand_over, "hand-over", 3)?;
    Ok(Places::default()
        .hook("hand-over", hand_over)
        .call("post", interface)
        .data("methods", table))
}

/// Proves that the method gives the task and its urgency to the function that adds to a queue, and that this one
/// takes work of Lyracord's urgency. Returns that function.
fn prove_post(
    search: &Search<'_>,
    background: Function,
    interface: Function,
) -> Result<Function, Unresolved> {
    const UNKNOWN: &str = "work for the interface is not queued like work for the background";
    let trace = Trace::new(search, interface);
    let shared = callees(search, background);
    let adds = trace.calls.iter().filter_map(|call| {
        let To::Function(target) = call.to else {
            return None;
        };
        let place = |argument| {
            let value = Value::of_argument(argument);
            call.arguments.iter().position(|given| *given == value)
        };
        let add = search.image().function_at(target)?;
        let is_shared = shared.contains(&add);
        is_shared.then_some((add, place(1)?, place(2)?))
    });
    let adds: Vec<_> = adds.collect();
    let [(add, _, urgency)] = adds[..] else {
        return Err(incompatible(UNKNOWN));
    };
    if !prove_untouched(search, interface, &trace, 1, &|_, _| false)?.is_kept {
        return Err(incompatible("the client's queue does not keep a task"));
    }
    let choices = Trace::with(search, add, &[(urgency, NORMAL)]).choices();
    let choices = choices.or_else(lost("the urgency in the client's queue"))?;
    if choices.is_empty() || choices.contains(&false) {
        return Err(incompatible("the client's queue has other urgencies"));
    }
    Ok(add)
}

/// The first function that gets the dispatcher: a share of a new object that starts with its counts.
fn hand_over(
    search: &Search<'_>,
    platform: Function,
    table: Address,
    (size, alignment): (u64, u64),
) -> Result<Function, Unresolved> {
    let trace = Trace::new(search, platform);
    let given = trace
        .calls
        .iter()
        .find(|call| call.arguments[2] == Value::Number(table.0));
    let function = given.and_then(|call| match call.to {
        To::Function(target) => search.image().function_at(target),
        To::Import(_) | To::Method(_) | To::Unknown => None,
    });
    let (Some(given), Some(function)) = (given, function) else {
        return Err(Unresolved::missing("first use of the dispatcher"));
    };
    let object = given.arguments[1].result_of();
    let made = trace.calls.iter().find(|call| Some(call.at) == object);
    let whole = [COUNTS + size, alignment.max(8)].map(Value::Number);
    let counts = Trace::new(search, function);
    let counts_first = counts.seen_accesses().iter().any(|access| {
        let place = (access.base, access.distance, access.size);
        access.is_written && place == (Value::of_argument(1), Some(0), 8)
    });
    if made.is_none_or(|made| made.arguments[..2] != whole) || !counts_first {
        return Err(incompatible(
            "the client shares its dispatcher in another way",
        ));
    }
    Ok(function)
}
