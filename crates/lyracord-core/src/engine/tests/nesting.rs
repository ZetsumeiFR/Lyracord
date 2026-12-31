//! Callbacks that use the engine on another thread and wait for it.

use super::super::UpdateError;
use super::*;

/// Runs `work` on a new thread and waits for it, as a callback should not but can.
fn on_another_thread<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    thread::spawn(work).join().expect("no panic")
}

#[test]
fn a_nested_event_that_runs_on_another_thread_passes_its_own_plugin_by() {
    let bench = Bench::new();
    let engine = bench.engine.clone();
    bench.start(Probe::new("a").on_message(move |_, event| {
        let (delivery, pending) = engine.begin(event.clone());
        on_another_thread(move || delivery.run());
        Ok(Verdict::Replace(
            text_of(pending.finish()).expect("not blocked"),
        ))
    }));
    bench.start(Probe::appending("z"));
    assert_eq!(
        send_aside(&bench, "14:30").recv_timeout(HANG),
        Ok(Some("14:30 z z".to_owned()))
    );
}

#[test]
fn an_event_that_only_runs_inside_a_call_passes_the_busy_plugin_by() {
    let bench = Bench::new();
    let (delivery, pending) = bench.engine.begin(message("14:30"));
    let mut delivery = Some(delivery);
    bench.start(Probe::new("a").on_message(move |_, _| {
        if let Some(delivery) = delivery.take() {
            delivery.run();
        }
        Ok(Verdict::Pass)
    }));
    bench.start(Probe::appending("z"));
    let outer = send_aside(&bench, "x");
    assert_eq!(outer.recv_timeout(HANG), Ok(Some("x z".to_owned())));
    assert_eq!(text_of(pending.finish()), Some("14:30 z".to_owned()));
}

#[test]
fn an_event_from_a_thread_the_engine_knows_nothing_about_waits_only_so_long() {
    let bench = Bench::waiting_at_most(Duration::ZERO);
    let engine = bench.engine.clone();
    bench.start(Probe::new("a").on_message(move |_, event| {
        let (engine, event) = (engine.clone(), event.clone());
        let inner = on_another_thread(move || engine.deliver(event));
        Ok(Verdict::Replace(text_of(inner).expect("not blocked")))
    }));
    bench.start(Probe::appending("z"));
    assert_eq!(
        send_aside(&bench, "14:30").recv_timeout(HANG),
        Ok(Some("14:30 z z".to_owned()))
    );
}

#[test]
fn a_callback_can_wait_for_changes_that_stop_its_own_plugin() {
    let bench = Arc::new(Bench::new());
    let journal = Journal::default();
    let (inner, seen) = (Arc::clone(&bench), journal.clone());
    bench.start(Probe::new("a").journaled(&journal).on_message(move |_, _| {
        let changing = Arc::clone(&inner);
        on_another_thread(move || {
            changing.add(Probe::new("new"), Origin::BuiltIn);
            changing.want("a", false);
            changing.want("a", true);
            changing.engine.set_ready_sites([].into());
        });
        seen.add(format!("{:?}", inner.state("a")));
        late()
    }));
    assert_eq!(
        send_aside(&bench, "x").recv_timeout(HANG),
        Ok(Some("x".to_owned()))
    );
    assert_eq!(journal.take(), ["a on", "Disabling", "a off"]);
    assert_eq!(
        bench.state("a"),
        unavailable("not ready in Discord: message-send")
    );
}

#[test]
fn sites_and_plugins_do_not_wait_for_a_read_of_the_settings() {
    let bench = Arc::new(Bench::new());
    bench.start(Probe::new("a"));
    let reader = Arc::clone(&bench);
    let done = aside(move || {
        reader
            .engine
            .update_settings(|| {
                reader.engine.set_ready_sites([].into());
                reader.add(Probe::new("b"), Origin::BuiltIn);
                reader.store.load().map(|loaded| loaded.settings)
            })
            .is_ok()
    });
    assert_eq!(done.recv_timeout(HANG), Ok(true));
    assert_eq!(
        bench.state("a"),
        unavailable("not ready in Discord: message-send")
    );
    assert_eq!(bench.state("b"), PluginState::Disabled);
}

#[test]
fn a_read_of_the_settings_inside_another_one_is_refused_and_later_ones_work() {
    let bench = Bench::waiting_at_most(Duration::ZERO);
    bench.start(Probe::new("a"));
    let read = || bench.store.load().map(|loaded| loaded.settings);
    let mut inner = Ok(());
    let outer = bench.engine.update_settings(|| {
        inner = bench
            .engine
            .update_settings(read)
            .map_err(|error| matches!(error, UpdateError::Busy));
        read()
    });
    assert_eq!(inner, Err(true));
    assert!(outer.is_ok());

    let failed = bench.engine.update_settings(|| Err("unreadable"));
    assert_eq!(failed, Err(UpdateError::Read("unreadable")));
    bench.want("a", false);
    assert_eq!(bench.state("a"), PluginState::Disabled);
}

#[test]
fn a_reader_that_panics_does_not_keep_others_from_reading() {
    let bench = Bench::waiting_at_most(Duration::ZERO);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        bench
            .engine
            .update_settings::<()>(|| panic!("the caller's own"))
    }));
    assert!(result.is_err());
    bench.start(Probe::new("a"));
    assert_eq!(bench.state("a"), PluginState::Enabled);
}
