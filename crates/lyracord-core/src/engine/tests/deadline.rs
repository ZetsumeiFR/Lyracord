//! The caller goes on at every point of a call. The worker stops at a chosen point, so the
//! order is given and not a matter of luck.

use std::cell::RefCell;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(in super::super) enum Point {
    /// The delivery has the plugin, and has not said so.
    Taken,
    /// The plugin may get the event, and is not marked as asked yet.
    Checked,
    Asked,
    InPlugin,
    Returned,
    /// Between two steps that must look like one from outside.
    Completing,
    Concluded,
    Published,
}

use Point::{Asked, Checked, Completing, Concluded, InPlugin, Published, Returned, Taken};

thread_local! {
    static STOP: RefCell<Option<(Point, Gate)>> = const { RefCell::new(None) };
}

/// Where the engine tells how far a worker is. Stops it once, on a thread with a stop.
pub(in super::super) fn reach(point: Point) {
    let gate = STOP.with_borrow_mut(|stop| stop.take_if(|(at, _)| *at == point));
    if let Some((_, gate)) = gate {
        gate.pass();
    }
}

/// Makes this thread stop at the point.
pub(super) fn stop_at(point: Point, gate: Gate) {
    STOP.set(Some((point, gate)));
}

type Answer = fn() -> Result<Verdict<String>, PluginError>;

#[test]
fn an_answer_counts_wholly_or_not_at_all_wherever_the_caller_goes_on() {
    let answers: [(Answer, Option<&str>, PluginState); 3] = [
        (|| Ok(Verdict::Block), None, PluginState::Enabled),
        (late, Some("late"), PluginState::Enabled),
        (
            || Err(PluginError(String::new())),
            Some("x"),
            faulted("failed while handling a message"),
        ),
    ];
    let mut wrong = Vec::new();
    for (answer, answered, state_after) in answers {
        for point in [
            Taken, Asked, InPlugin, Returned, Completing, Concluded, Published,
        ] {
            for fault in [false, true] {
                let (got, state, journal) = go_on_at(point, fault, answer);
                let in_time = [Completing, Concluded, Published].contains(&point);
                let expected = if in_time { answered } else { Some("x") };
                let expected_state = match (point, fault) {
                    (Taken, _) => PluginState::Enabled,
                    (Asked | InPlugin | Returned, true) => {
                        faulted("did not answer in time while handling a message")
                    }
                    _ => state_after.clone(),
                };
                // Nobody is asked after the caller went on. When it had to let a step end
                // first, the worker may have reached the next plugin before it.
                let asked_well = match point {
                    Taken => journal.is_empty(),
                    Asked | InPlugin | Returned | Published => journal == ["a"],
                    // The first is a stage for withdrawals and not tried here.
                    Checked | Completing | Concluded => journal[0] == "a",
                };
                if got.as_deref() != expected || state != expected_state || !asked_well {
                    wrong.push(format!(
                        "{point:?}, fault {fault}: {got:?} instead of {expected:?}, {state:?}, {journal:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Lets a worker run up to the point, goes on as the caller, and then lets the worker end.
fn go_on_at(
    point: Point,
    fault: bool,
    answer: Answer,
) -> (Option<String>, PluginState, Vec<String>) {
    let bench = Bench::new();
    let journal = Journal::default();
    for (id, answer) in [("a", answer), ("b", || Ok(Verdict::Pass))] {
        let asked = journal.clone();
        bench.start(Probe::new(id).on_message(move |_, _| {
            asked.add(id);
            reach(InPlugin);
            answer()
        }));
    }
    let (delivery, pending) = bench.engine.begin(message("x"));
    let (gate, go, arrived) = gate();
    let worker = aside(move || {
        stop_at(point, gate);
        delivery.run();
    });
    arrived.recv_timeout(HANG).expect("at the point");
    // The worker stands still, so the lock is either free or held for as long as it does.
    let must_wait = pending.would_wait();
    if must_wait {
        go.send(()).expect("the worker waits");
    }
    let outcome = if fault {
        pending.fault_late()
    } else {
        pending.finish()
    };
    if !must_wait {
        go.send(()).expect("the worker waits");
    }
    worker.recv_timeout(HANG).expect("the worker ends");
    (text_of(outcome), bench.state("a"), journal.take())
}

#[test]
fn a_reserved_plugin_does_not_get_a_message_after_its_permission_was_withdrawn() {
    let bench = Bench::new();
    let seen = Journal::default();
    let guest = seen.clone();
    bench.start_guest(
        Probe::new("a")
            .with(needs_storage)
            .on_message(move |host, event| {
                guest.add(format!("{} {:?}", event.text, host.storage_get("k")));
                Ok(Verdict::Block)
            }),
    );
    bench.start(Probe::appending("z"));
    let (delivery, pending) = bench.engine.begin(message("14:30"));
    let (gate, go, arrived) = gate();
    let done = aside(move || {
        stop_at(Taken, gate);
        delivery.run();
    });
    arrived.recv_timeout(HANG).expect("reserved");
    bench.change(|edit| edit.revoke_permissions(&plugin_id("a")));
    let stored = bench.store.load().expect("readable").settings;
    assert!(stored.granted(&plugin_id("a")).is_empty());
    assert_eq!(bench.state("a"), PluginState::Disabling);
    assert_eq!(seen.take(), [""; 0]);

    go.send(()).expect("the worker waits");
    done.recv_timeout(HANG).expect("the worker ends");
    assert_eq!(text_of(pending.finish()), Some("14:30 z".to_owned()));
    assert!(matches!(bench.state("a"), PluginState::Unavailable { .. }));
    assert_eq!(seen.take(), [""; 0], "delivered after the withdrawal");
}
