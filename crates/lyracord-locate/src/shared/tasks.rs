//! How the client handles a task, read from the code that queues, runs and drops those of the interface.
//!
//! The library makes tasks of its own in the client's form. So each place that the client touches in one, and
//! each method that it calls, has to be one that the library fills. That it touches no other is only known when the
//! task was followed to its end on every path: see [`Followed`](crate::trace::Followed).

use std::collections::HashSet;
use std::rc::Rc;

use lyracord_image::Function;

use super::calls::{callees, callers};
use crate::trace::{Access, Called, LARGE_RESULT, Lost, To, Trace, Uses, Value};
use crate::{Search, Unresolved, exactly_one};

/// Places in a task: the address of its methods, the word with its state, who waits, where and when it was made.
const METHODS: u64 = 0x00;
const STATE: u64 = 0x08;
const WAITING: u64 = 0x10;
const MADE_AT: u64 = 0x28;
const SECONDS: u64 = 0x30;
const NANOSECONDS: u64 = 0x38;
/// Places in its methods, six in all. The last one is no method but a number for the third.
const CANCEL: u64 = 0x10;
const DESTROY: u64 = 0x18;
const RUN: u64 = 0x20;
const SIZE: u64 = 0x28;

/// Functions that only lead to another one, one behind the other.
const MOST_HOPS: usize = 3;

/// A running step or a dropping step is a few instructions, a function that could be one not many more.
const LONGEST_STEP: u64 = 1024;

/// Calls inside calls through which a task is followed to its queue.
const DEPTH: usize = 6;

const OTHER_RUN: &str = "the client's event loop runs its tasks in an unknown way";
const OTHER_PLACES: &str = "the client's event loop uses other places of a task";
const OTHER_QUEUE: &str = "the client's queue looks into a task";

pub(super) fn incompatible(reason: &str) -> Unresolved {
    Unresolved::incompatible(reason)
}

/// What a lost trail means for a proof about something: it cannot be made.
pub(super) fn lost(what: &str) -> impl Fn(Lost) -> Unresolved {
    move |lost| Unresolved::incompatible(format!("{what} cannot be followed through {lost}"))
}

/// A step that handles a task is not what it was. Which of several functions it would be is not known, so this is
/// only said when none is left.
struct Other;

impl From<Lost> for Other {
    fn from(_: Lost) -> Self {
        Self
    }
}

fn whole(uses: crate::trace::Followed<Uses<'_>>) -> Result<Uses<'_>, Other> {
    uses.or_else(Other::from)
}

fn require(is_so: bool) -> Result<(), Other> {
    if is_so { Ok(()) } else { Err(Other) }
}

/// Which function of the client drops a task of the queue that this function adds to, or that this one runs.
pub(super) fn drop_step(search: &Search<'_>, user: Function) -> Result<Function, Unresolved> {
    let steps = callees(search, user)
        .into_iter()
        .filter(|called| prove_drop(search, *called).is_ok());
    let steps: HashSet<_> = steps.collect();
    if steps.is_empty() {
        return Err(incompatible("the client drops its tasks in an unknown way"));
    }
    exactly_one("step that drops a task", steps)
}

/// Drops the work, then frees the task, and does nothing else with it but to note both in its state.
fn prove_drop(search: &Search<'_>, function: Function) -> Result<(), Other> {
    let trace = behind_hops(search, function)?;
    // The task itself, or where its address is.
    let argument = Value::of_argument(0);
    prove_drop_of(search, &trace, argument.field(0))
        .or_else(|Other| prove_drop_of(search, &trace, argument))
}

fn prove_drop_of(search: &Search<'_>, trace: &Trace, task: Value) -> Result<(), Other> {
    let methods = task.field(METHODS);
    let only_call = |place| {
        let is_it = |call: &&Called| call.to == To::Method(methods.field(place));
        let mut calls = trace.calls.iter().filter(is_it);
        calls.next().filter(|_| calls.next().is_none()).ok_or(Other)
    };
    let (cancel, destroy) = (only_call(CANCEL)?, only_call(DESTROY)?);

    let uses = whole(trace.uses_of(search, task))?;
    let is_known = |access: &Access| match access.distance {
        Some(METHODS) => access.size == 8 && !access.is_written,
        Some(STATE) => access.size == 8,
        Some(WAITING) => access.size <= 16,
        Some(distance) => distance == WAITING + 8 && access.size == 8,
        None => false,
    };
    require(uses.accesses.iter().all(is_known))?;
    require(
        uses.accesses
            .iter()
            .any(|access| access.distance == Some(STATE)),
    )?;
    require(uses.stored.is_empty() && uses.returned.is_empty())?;
    let gets_task = |(call, place, added): &(&Called, u8, u64)| {
        [cancel.at, destroy.at].contains(&call.at) && (*place, *added) == (0, 0)
    };
    require(uses.given.len() == 2 && uses.given.iter().all(gets_task))?;
    require(!whole(trace.uses_after(search, cancel.at, task))?.is_empty())?;
    require(whole(trace.uses_after(search, destroy.at, task))?.is_empty())?;

    // Both methods get the task, which leads to the others. They are the library's own.
    let own = [cancel.at, destroy.at];
    prove_methods(search, trace, methods, &[CANCEL, DESTROY, SIZE], &own)?;
    // The number goes to the method that it is for. The library leaves it at zero.
    let size = whole(trace.uses_besides(search, methods.field(SIZE), &own))?;
    let is_for_cancel = size.given.iter().all(|(call, _, _)| call.at == cancel.at);
    require(is_for_cancel && size.accesses.is_empty() && size.stored.is_empty())
}

/// Reads only these places of a task's methods, each as a whole, and gives their address to nobody. The `known`
/// calls get the task, and it is shown what they do with it.
fn prove_methods(
    search: &Search<'_>,
    trace: &Trace,
    methods: Value,
    places: &[u64],
    known: &[u64],
) -> Result<(), Other> {
    let uses = whole(trace.uses_besides(search, methods, known))?;
    let is_known = |access: &Access| {
        let is_place = access.distance.is_some_and(|place| places.contains(&place));
        is_place && access.size == 8 && !access.is_written
    };
    // On arm64 their address can still be in the register for a large result when one of them is called. Those are the
    // library's own, which have none.
    let is_left_over = |(call, place, _): &(&Called, u8, u64)| {
        let mut own = places.iter().map(|place| To::Method(methods.field(*place)));
        *place == LARGE_RESULT && own.any(|own| own == call.to)
    };
    let is_secret =
        uses.given.iter().all(is_left_over) && uses.stored.is_empty() && uses.returned.is_empty();
    // To call a method is to read its place.
    require(is_secret && uses.accesses.iter().all(is_known))
}

/// Follows a function that does nothing with its argument but jump to another one with it.
fn behind_hops(search: &Search<'_>, mut function: Function) -> Result<Rc<Trace>, Other> {
    for _ in 0..MOST_HOPS {
        require(function.end.0 - function.start.0 <= LONGEST_STEP)?;
        let trace = Trace::new(search, function);
        let [only] = &trace.calls[..] else {
            return Ok(trace);
        };
        let (To::Function(target), Value::Of(..)) = (only.to, only.arguments[0]) else {
            return Ok(trace);
        };
        let uses = whole(trace.uses_of(search, Value::of_argument(0)))?;
        let is_hop = uses.accesses.is_empty()
            && uses.stored.is_empty()
            && only.arguments[0] == Value::of_argument(0);
        if !is_hop {
            return Ok(trace);
        }
        function = search.image().function_at(target).ok_or(Other)?;
    }
    Err(Other)
}

/// The one thing that the step which runs a task does.
fn prove_run(search: &Search<'_>, function: Function) -> Result<(), Other> {
    let trace = behind_hops(search, function)?;
    let task = Value::of_argument(0);
    let [call] = &trace.calls[..] else {
        return Err(Other);
    };
    require(is_run(call, task))?;
    let uses = whole(trace.uses_of(search, task))?;
    require(uses.accesses.iter().all(is_address_of_methods))?;
    require(uses.stored.is_empty() && uses.returned.is_empty() && uses.given.len() == 1)?;
    prove_methods(search, &trace, task.field(METHODS), &[RUN], &[call.at])
}

fn is_address_of_methods(access: &Access) -> bool {
    (access.distance, access.size, access.is_written) == (Some(METHODS), 8, false)
}

fn is_run(call: &Called, task: Value) -> bool {
    call.arguments[0] == task && call.to == To::Method(task.field(METHODS).field(RUN))
}

/// Proves that this function, which gets each task of the interface, takes note of where and when it was made,
/// runs it with its own method, and leaves it alone afterwards.
pub(super) fn prove_handler(search: &Search<'_>, handler: Function) -> Result<(), Unresolved> {
    let trace = Trace::new(search, handler);
    let (run, task) = run_in(search, &trace).ok_or_else(|| incompatible(OTHER_RUN))?;
    let is_lost = lost("a task in the client's event loop");
    let uses = trace.uses_of(search, task).or_else(&is_lost)?;
    let is_known = |access: &Access| {
        let size = u64::from(access.size);
        let place = access.distance.unwrap_or(u64::MAX);
        let is_origin = place >= MADE_AT && place.saturating_add(size) <= NANOSECONDS + 4;
        is_address_of_methods(access) || is_origin && !access.is_written
    };
    let is_only_run = uses
        .given
        .iter()
        .all(|(call, place, added)| call.at == run && (*place, *added) == (0, 0));
    let is_noted = trace.calls.iter().any(|call| {
        call.arguments[..3] == [SECONDS, NANOSECONDS, MADE_AT].map(|place| task.field(place))
    });
    let rest = trace.uses_after(search, run, task).or_else(&is_lost)?;
    let is_right = uses.accesses.iter().all(is_known)
        && is_only_run
        && is_noted
        && uses.stored.is_empty()
        && uses.returned.is_empty()
        && rest.is_empty();
    // Only a loop that runs the task itself looks at the methods.
    let methods = prove_methods(search, &trace, task.field(METHODS), &[RUN], &[run]);
    if !is_right || methods.is_err() {
        return Err(incompatible(OTHER_PLACES));
    }
    Ok(())
}

/// Where a function runs a task, and the task.
fn run_in(search: &Search<'_>, trace: &Trace) -> Option<(u64, Value)> {
    let mut runs = trace.calls.iter().filter(|call| {
        let task = call.arguments[0];
        matches!(task, Value::Of(..))
            && match call.to {
                To::Function(target) => search
                    .image()
                    .function_at(target)
                    .is_some_and(|step| step.start == target && prove_run(search, step).is_ok()),
                To::Method(_) => task.has_methods() && is_run(call, task),
                To::Import(_) | To::Unknown => false,
            }
    });
    let run = runs.next()?;
    runs.next().is_none().then_some((run.at, run.arguments[0]))
}

/// The event loop's own handler: it runs a task, drops it with this step when that fails, and is known to the
/// loop by its address alone. The thread for other work has such a function too, which is called by name.
pub(super) fn handler(search: &Search<'_>, drop_step: Function) -> Result<Function, Unresolved> {
    let (image, index) = (search.image(), search.index());
    let is_known_by_address = |function: &Function| {
        index.calls_to(function.start).is_empty() && !image.pointer_slots(function.start).is_empty()
    };
    let handlers = callers(search, drop_step)
        .into_iter()
        .filter(is_known_by_address)
        .filter(|function| run_in(search, &Trace::new(search, *function)).is_some());
    let handlers: HashSet<_> = handlers.collect();
    if handlers.is_empty() {
        return Err(incompatible(OTHER_RUN));
    }
    exactly_one("handler of the event loop", handlers)
}

/// What becomes of a task that a function gets.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Fate {
    /// It lies in memory that the function was given, such as a queue.
    pub(super) is_kept: bool,
    /// The function gives it back.
    is_returned: bool,
}

/// Proves that a function, and every function that it hands the task to, only hands it on and reads nothing in it.
/// `given_away` tells which calls end the way.
pub(super) fn prove_untouched(
    search: &Search<'_>,
    function: Function,
    trace: &Trace,
    argument: u8,
    given_away: &dyn Fn(&Called, u8) -> bool,
) -> Result<Fate, Unresolved> {
    prove_untouched_within(search, function, trace, argument, given_away, DEPTH)
}

fn prove_untouched_within(
    search: &Search<'_>,
    function: Function,
    trace: &Trace,
    argument: u8,
    given_away: &dyn Fn(&Called, u8) -> bool,
    depth: usize,
) -> Result<Fate, Unresolved> {
    let is_lost = lost("a task in the client's queue");
    let mut fate = Fate::default();
    // A function that gives it back makes another name for it.
    let mut names = vec![Value::of_argument(argument)];
    while let Some(task) = names.pop() {
        let uses = trace.uses_of(search, task).or_else(&is_lost)?;
        if !uses.accesses.is_empty() {
            return Err(incompatible(OTHER_QUEUE));
        }
        fate.is_kept |= !uses.stored.is_empty();
        fate.is_returned |= !uses.returned.is_empty();
        for (call, place, added) in uses.given {
            if given_away(call, place) {
                continue;
            }
            let target = match call.to {
                To::Function(target) => search.image().function_at(target),
                To::Import(_) | To::Method(_) | To::Unknown => None,
            };
            let target = target.filter(|target| added == 0 && depth > 0 && *target != function);
            let Some(target) = target else {
                return Err(incompatible(
                    "the client's queue hands a task to an unknown function",
                ));
            };
            let inner = Trace::new(search, target);
            let of_target =
                prove_untouched_within(search, target, &inner, place, given_away, depth - 1)?;
            fate.is_kept |= of_target.is_kept;
            if of_target.is_returned {
                names.extend(Value::results_of(call.at));
            }
        }
    }
    Ok(fate)
}
