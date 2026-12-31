//! Turning a plugin off, or taking a permission back, while a call into it runs.

use super::*;

#[test]
fn turning_a_plugin_off_during_a_call_does_not_wait_and_drops_the_answer() {
    let bench = Bench::new();
    let journal = Journal::default();
    let (gate, go, arrived) = gate();
    bench.start(gated("a", gate, late).journaled(&journal));
    bench.start(Probe::appending("b"));
    let first = send_aside(&bench, "x");
    arrived.recv_timeout(HANG).expect("in the call");

    bench.want("a", false);
    assert_eq!(bench.state("a"), PluginState::Disabling);
    assert_eq!(journal.take(), ["a on"], "stopped during a call");
    // An event that arrives now passes the plugin by.
    assert_eq!(bench.send("y"), Some("y b".to_owned()));

    go.send(()).expect("still in the call");
    assert_eq!(first.recv_timeout(HANG), Ok(Some("x b".to_owned())));
    assert_eq!(bench.state("a"), PluginState::Disabled);
    assert_eq!(journal.take(), ["a off"]);
}

#[test]
fn an_answer_from_an_earlier_enabling_is_dropped() {
    let bench = Bench::new();
    let journal = Journal::default();
    let (gate, go, arrived) = gate();
    bench.start(gated("a", gate, late).journaled(&journal));
    let first = send_aside(&bench, "x");
    arrived.recv_timeout(HANG).expect("in the call");
    bench.want("a", false);
    bench.want("a", true);
    go.send(()).expect("still in the call");
    assert_eq!(first.recv_timeout(HANG), Ok(Some("x".to_owned())));
    assert_eq!(bench.state("a"), PluginState::Enabled);
    assert_eq!(journal.take(), ["a on", "a off", "a on"]);

    go.send(()).expect("the plugin lives");
    assert_eq!(bench.send("y"), Some("late".to_owned()));
}

#[test]
fn a_failure_after_the_plugin_was_turned_off_is_still_shown() {
    let bench = Bench::new();
    let journal = Journal::default();
    let (gate, go, arrived) = gate();
    bench.start(gated("a", gate, || panic!("{SECRET}")).journaled(&journal));
    let first = send_aside(&bench, "x");
    arrived.recv_timeout(HANG).expect("in the call");
    bench.want("a", false);
    go.send(()).expect("still in the call");
    assert_eq!(first.recv_timeout(HANG), Ok(Some("x".to_owned())));
    assert_eq!(
        bench.state("a"),
        faulted("crashed while handling a message")
    );
    assert_eq!(journal.take(), ["a on"], "called after a crash");
}

#[test]
fn turning_a_plugin_off_while_it_starts_stops_it_afterwards() {
    let bench = Bench::new();
    let journal = Journal::default();
    let (gate, go, arrived) = gate();
    let stops = journal.clone();
    bench.add(
        Probe::appending("a")
            .on_enable(move |_| {
                gate.pass();
                Ok(())
            })
            .on_disable(move |_| {
                stops.add("off");
                Ok(())
            }),
        Origin::BuiltIn,
    );
    let wanted = bench
        .store
        .update(|edit| {
            edit.set_wanted(&plugin_id("a"), true);
            Ok(())
        })
        .expect("saved")
        .settings;
    let engine = bench.engine.clone();
    let starting = aside(move || engine.update_settings(|| Ok::<_, ()>(wanted)));
    arrived.recv_timeout(HANG).expect("starting");
    assert_eq!(bench.state("a"), PluginState::Enabling);
    assert_eq!(bench.send("x"), Some("x".to_owned()));

    bench.want("a", false);
    assert_eq!(bench.state("a"), PluginState::Disabling);
    go.send(()).expect("still starting");
    assert_eq!(starting.recv_timeout(HANG), Ok(Ok(())));
    assert_eq!(bench.state("a"), PluginState::Disabled);
    assert_eq!(journal.take(), ["off"]);
}

#[test]
fn a_permission_withdrawn_during_a_call_holds_for_the_next_host_call() {
    let bench = Bench::new();
    let id = plugin_id("guest");
    let (gate, go, arrived) = gate();
    let journal = Journal::default();
    let seen = journal.clone();
    bench.add(
        Probe::new("guest")
            .with(|manifest| {
                manifest.permissions.insert(Permission::Storage);
            })
            .on_message(move |host, _| {
                seen.add(format!("{:?}", host.storage_set("key", b"1")));
                gate.pass();
                seen.add(format!("{:?}", host.storage_set("key", b"2")));
                late()
            }),
        Origin::ThirdParty,
    );
    bench.change(|edit| {
        edit.set_wanted(&id, true);
        edit.grant(&id, &Permission::ALL.into());
    });
    let first = send_aside(&bench, "x");
    arrived.recv_timeout(HANG).expect("in the call");
    bench.change(|edit| edit.revoke_permissions(&id));
    go.send(()).expect("still in the call");
    assert_eq!(first.recv_timeout(HANG), Ok(Some("x".to_owned())));
    assert_eq!(journal.take(), ["Ok(())", "Err(PermissionDenied(Storage))"]);
}
