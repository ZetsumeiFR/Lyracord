//! Something is taken away from a plugin at every stage of a delivery. What counts is whether
//! the call had started when the withdrawal returned.

use std::fmt::Debug;

use lyracord_api::Telemetry;

use super::super::Event;
use super::deadline::{Point, stop_at};
use super::witness::Witness;
use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Withdrawn {
    Permission,
    Wish,
    RequiredSite,
    OptionalSite,
    /// Turned off and on again, so the plugin is wanted but has to start afresh.
    Registration,
}

use Withdrawn::{OptionalSite, Permission as Grant, Registration, RequiredSite, Wish};

const ALL_WITHDRAWN: [Withdrawn; 5] = [Grant, Wish, RequiredSite, OptionalSite, Registration];

/// `None` is before the delivery runs.
const STAGES: [Option<Point>; 9] = [
    None,
    Some(Point::Taken),
    Some(Point::Checked),
    Some(Point::Asked),
    Some(Point::InPlugin),
    Some(Point::Returned),
    Some(Point::Completing),
    Some(Point::Concluded),
    Some(Point::Published),
];

/// The third-party plugin "a", which blocks, and the built-in "z" after it, which passes.
fn witnesses(site: SiteId, withdrawn: Withdrawn) -> (Bench, Journal) {
    let bench = Bench::new();
    let journal = Journal::default();
    for (id, origin) in [("a", Origin::ThirdParty), ("z", Origin::BuiltIn)] {
        let mut manifest = Probe::new(id).manifest.clone();
        manifest.permissions = Permission::ALL.into();
        manifest.required_sites = [site].into();
        if withdrawn == OptionalSite {
            manifest.optional_sites = std::mem::take(&mut manifest.required_sites);
        }
        let plugin = Witness {
            manifest,
            journal: journal.clone(),
            blocks: id == "a",
        };
        bench
            .engine
            .register(Box::new(plugin), origin)
            .expect("registered");
    }
    bench.change(|edit| {
        edit.grant(&plugin_id("a"), &Permission::ALL.into());
        edit.set_wanted(&plugin_id("a"), true);
        edit.set_wanted(&plugin_id("z"), true);
    });
    (bench, journal)
}

fn withdraw(bench: &Bench, site: SiteId, withdrawn: Withdrawn) {
    match withdrawn {
        Grant => bench.change(|edit| edit.revoke_permissions(&plugin_id("a"))),
        Wish => bench.want("a", false),
        RequiredSite | OptionalSite => {
            let others = SiteId::ALL.into_iter().filter(|one| *one != site);
            bench.engine.set_ready_sites(others.collect());
        }
        Registration => {
            bench.want("a", false);
            bench.want("a", true);
        }
    }
}

/// Withdraws while the worker stands at the stage, and returns what is wrong.
fn try_stage<E: Event + PartialEq + Debug>(
    event: &E,
    withdrawn: Withdrawn,
    stage: Option<Point>,
) -> Option<String> {
    let (bench, journal) = witnesses(E::SITE, withdrawn);
    let (delivery, pending) = bench.engine.begin(event.clone());
    let mut leak = false;
    if let Some(point) = stage {
        let (gate, go, arrived) = gate();
        let worker = aside(move || {
            stop_at(point, gate);
            delivery.run();
        });
        arrived.recv_timeout(HANG).expect("at the point");
        if point == Point::Checked && bench.engine.shared.slots()[0].would_wait() {
            // The withdrawal could not return now, so it comes after the whole call.
            go.send(()).expect("the worker waits");
            worker.recv_timeout(HANG).expect("the worker ends");
            withdraw(&bench, E::SITE, withdrawn);
        } else {
            leak = point == Point::Checked;
            withdraw(&bench, E::SITE, withdrawn);
            go.send(()).expect("the worker waits");
            worker.recv_timeout(HANG).expect("the worker ends");
        }
    } else {
        withdraw(&bench, E::SITE, withdrawn);
        delivery.run();
    }

    let site_gone = matches!(withdrawn, RequiredSite | OptionalSite);
    // A plugin that has started afresh may get an event that nobody had asked it about.
    let asked = match stage {
        None => withdrawn == Registration,
        Some(point) => point != Point::Taken,
    };
    let blocked = match stage {
        None | Some(Point::Checked | Point::Concluded | Point::Published) => asked,
        Some(Point::Taken) => false,
        // Losing an optional site leaves the plugin enabled, so a call that runs may finish.
        Some(Point::Asked | Point::InPlugin | Point::Returned | Point::Completing) => {
            withdrawn == OptionalSite
        }
    };
    let mut expected = Vec::new();
    if asked {
        let closed = withdrawn == Grant && matches!(stage, Some(Point::Asked | Point::InPlugin));
        expected.push("a was asked");
        expected.push(if closed {
            "a storage denied"
        } else {
            "a storage open"
        });
    }
    if !blocked && !site_gone {
        expected.push("z was asked");
    }
    let expected_outcome = if blocked {
        Outcome::Blocked
    } else {
        Outcome::Continue(event.clone())
    };
    let settled = matches!(
        (withdrawn, bench.state("a")),
        (Grant | RequiredSite, PluginState::Unavailable { .. })
            | (Wish, PluginState::Disabled)
            | (OptionalSite | Registration, PluginState::Enabled)
    );
    let (outcome, seen) = (pending.finish(), journal.take());
    let good = outcome == expected_outcome && seen == expected && settled && !leak;
    (!good).then(|| {
        format!(
            "{} {withdrawn:?} at {stage:?}: {seen:?}, {outcome:?}, {:?}, check apart from asking: {leak}",
            E::SITE,
            bench.state("a")
        )
    })
}

fn wrong_at_any_stage<E: Event + PartialEq + Debug>(event: &E) -> Vec<String> {
    ALL_WITHDRAWN
        .into_iter()
        .flat_map(|withdrawn| STAGES.map(|stage| try_stage(event, withdrawn, stage)))
        .flatten()
        .collect()
}

fn assert_none(wrong: &[String]) {
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn upload() -> UploadName {
    UploadName {
        name: "lyracord-test.png".to_owned(),
    }
}

const TYPING: Typing = Typing {
    channel: ChannelId(1),
};

#[test]
fn no_message_starts_a_call_after_a_withdrawal() {
    assert_none(&wrong_at_any_stage(&message(SECRET)));
}

#[test]
fn no_edit_starts_a_call_after_a_withdrawal() {
    assert_none(&wrong_at_any_stage(&MessageSend {
        kind: MessageKind::Edit,
        ..message(SECRET)
    }));
}

#[test]
fn no_upload_starts_a_call_after_a_withdrawal() {
    assert_none(&wrong_at_any_stage(&upload()));
}

#[test]
fn no_typing_notice_starts_a_call_after_a_withdrawal() {
    assert_none(&wrong_at_any_stage(&TYPING));
}

#[test]
fn no_report_starts_a_call_after_a_withdrawal() {
    assert_none(&wrong_at_any_stage(&Telemetry::Usage));
}

/// The second event finds the plugin busy, and the withdrawal comes before it is free.
fn asked_after_waiting<E: Event>(event: &E, withdrawn: Withdrawn) -> usize {
    let (bench, journal) = witnesses(E::SITE, withdrawn);
    let (gate, go, arrived) = gate();
    let (engine, first) = (bench.engine.clone(), event.clone());
    let busy = aside(move || {
        stop_at(Point::InPlugin, gate);
        drop(engine.deliver(first));
    });
    arrived.recv_timeout(HANG).expect("in the call");
    let (engine, second) = (bench.engine.clone(), event.clone());
    let waiting = aside(move || drop(engine.deliver(second)));
    withdraw(&bench, E::SITE, withdrawn);
    go.send(()).expect("still in the call");
    for one in [busy, waiting] {
        one.recv_timeout(HANG).expect("the worker ends");
    }
    let lines = journal.take();
    lines.iter().filter(|line| *line == "a was asked").count()
}

#[test]
fn an_event_that_waited_through_a_withdrawal_is_not_delivered() {
    for withdrawn in [Grant, Wish, RequiredSite, OptionalSite] {
        assert_eq!(
            [
                asked_after_waiting(&message(SECRET), withdrawn),
                asked_after_waiting(&upload(), withdrawn),
                asked_after_waiting(&TYPING, withdrawn),
                asked_after_waiting(&Telemetry::Crash, withdrawn),
            ],
            [1; 4],
            "{withdrawn:?}"
        );
    }
}
