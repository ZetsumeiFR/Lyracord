//! How everything is drawn again: the app has a list of effects, and "refresh all windows" is one of them.

use lyracord_image::Function;

use super::calls::{callees, is_called_often, takes_at_most, users};
use super::tasks::{incompatible, lost};
use crate::trace::{Called, To, Trace, Value};
use crate::{Places, Search, Unresolved, exactly_one};

/// The client has one function for a redraw of the whole app. It calls the one that lists the refresh
/// and, through another, the one that lists any effect; the two share the code that makes the list
/// longer. Whatever wants a frame has the app in neither, so the second one is hooked: it is called with
/// the app for every change of the interface.
pub(super) fn locate(search: &Search<'_>) -> Result<Places, Unresolved> {
    let text = search.image().find("mana-gpui: app-wide redraw");
    let text = exactly_one("text of the redraw", text)?;
    let redraw = exactly_one("redraw of the app", users(search, text))?;
    let called = callees(search, redraw);
    let rare = |function| {
        let mut callees = callees(search, function);
        callees.retain(|callee| !is_called_often(search, *callee));
        callees
    };
    let mut found = Vec::new();
    for between in &called {
        for queue in callees(search, *between) {
            if called.contains(&queue) || !is_called_often(search, queue) {
                continue;
            }
            let of_queue = rare(queue);
            found.extend(
                called
                    .iter()
                    .filter(|refresh| *refresh != between && !is_called_often(search, **refresh))
                    .filter(|refresh| !rare(**refresh).is_disjoint(&of_queue))
                    .map(|refresh| (queue, *refresh)),
            );
        }
    }
    let (queue, refresh) = exactly_one("refresh in the list of effects", found)?;
    takes_at_most(search, queue, "queue-effect", 2)?;
    takes_at_most(search, refresh, "refresh-windows", 1)?;
    prove_same_list(search, queue, refresh)?;
    Ok(Places::default()
        .hook("queue-effect", queue)
        .call("refresh-windows", refresh))
}

/// Proves that both functions get the same app and add to the same list in it: they give the same part of their
/// first argument to the function that makes the list longer. The refresh gives its app to nobody else.
fn prove_same_list(
    search: &Search<'_>,
    queue: Function,
    refresh: Function,
) -> Result<(), Unresolved> {
    const OTHER: &str = "a refresh is not added to the list of effects";
    let app = Value::of_argument(0);
    let of_refresh = Trace::new(search, refresh);
    let uses = of_refresh
        .uses_of(search, app)
        .or_else(lost("the app in a refresh"))?;
    let [(longer, 0, list)] = uses.given[..] else {
        return Err(incompatible(OTHER));
    };
    let of_queue = Trace::new(search, queue);
    let is_same = |call: &Called| call.to == longer.to && call.arguments[0] == app.plus(list);
    if !matches!(longer.to, To::Function(_)) || !of_queue.calls.iter().any(is_same) {
        return Err(incompatible(OTHER));
    }
    Ok(())
}
