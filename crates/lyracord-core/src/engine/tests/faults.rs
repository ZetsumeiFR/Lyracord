use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::RegisterError;
use super::*;

#[test]
fn a_failure_while_starting_or_stopping_faults_only_that_plugin() {
    fn fails(_: &dyn Host) -> Result<(), PluginError> {
        Err(PluginError("no\nroom".to_owned()))
    }
    fn panics(_: &dyn Host) -> Result<(), PluginError> {
        panic!("{SECRET}")
    }
    for (hook, starting, stopping) in [
        (
            fails as fn(&dyn Host) -> _,
            "failed while starting: no room",
            "failed while stopping: no room",
        ),
        (panics, "crashed while starting", "crashed while stopping"),
    ] {
        let bench = Bench::new();
        bench.add(Probe::new("a").on_enable(hook), Origin::BuiltIn);
        // Without a message its error text is known to be harmless.
        bench.add(
            Probe::new("b")
                .on_disable(hook)
                .with(|manifest| manifest.permissions.clear()),
            Origin::BuiltIn,
        );
        bench.add(Probe::appending("c"), Origin::BuiltIn);
        let all = |wanted| {
            bench.change(|edit| {
                for id in ["a", "b", "c"] {
                    edit.set_wanted(&plugin_id(id), wanted);
                }
            });
        };

        all(true);
        assert_eq!(bench.state("a"), faulted(starting));
        assert_eq!(bench.state("b"), PluginState::Enabled);
        assert_eq!(bench.send("x"), Some("x c".to_owned()));

        all(false);
        assert_eq!(bench.state("a"), PluginState::Disabled);
        assert_eq!(bench.state("b"), faulted(stopping));
        assert_eq!(bench.state("c"), PluginState::Disabled);

        bench.want("b", true);
        assert_eq!(bench.state("b"), PluginState::Enabled);
    }
}

#[test]
fn a_fault_stays_until_the_user_turns_the_plugin_off() {
    let bench = Bench::new();
    let journal = Journal::default();
    let mut calls = 0;
    bench.start(
        Probe::new("one")
            .journaled(&journal)
            .on_message(move |_, _| {
                calls += 1;
                assert!(calls > 1, "{SECRET}");
                Ok(Verdict::Replace("works".to_owned()))
            }),
    );
    assert_eq!(bench.send("x"), Some("x".to_owned()));
    let fault = faulted("crashed while handling a message");
    assert_eq!(bench.state("one"), fault);

    bench.engine.set_ready_sites([].into());
    bench.engine.set_ready_sites(SiteId::ALL.into());
    bench.change(|edit| edit.set_active_theme(Some("dusk".to_owned())));
    assert_eq!(bench.state("one"), fault);
    assert_eq!(bench.send("x"), Some("x".to_owned()));

    bench.want("one", false);
    assert_eq!(bench.state("one"), PluginState::Disabled);
    bench.want("one", true);
    assert_eq!(bench.send("x"), Some("works".to_owned()));
    assert_eq!(journal.take(), ["one on", "one on"]);
}

#[test]
fn an_error_text_is_shown_only_while_it_cannot_hold_private_text() {
    // Fails at the second start, before or after the plugin was given a message.
    let second_start = |sent: Option<&str>| {
        let bench = Bench::new();
        let mut starts = 0;
        bench.start_guest(Probe::new("one").on_enable(move |_| {
            starts += 1;
            if starts == 1 {
                return Ok(());
            }
            Err(PluginError(SECRET.repeat(100)))
        }));
        if let Some(text) = sent {
            bench.send(text);
        }
        bench.want("one", false);
        bench.want("one", true);
        bench.state("one")
    };
    let start: String = SECRET.repeat(100).chars().take(200).collect();
    assert_eq!(
        second_start(None),
        faulted(&format!("failed while starting: {start}"))
    );
    assert_eq!(second_start(Some(SECRET)), faulted("failed while starting"));

    // The storage may hold a text from an earlier session.
    let memory = Memory::default();
    *memory.value.lock().expect("value") = Some(SECRET.into());
    let bench = Bench::with(memory);
    bench.start_guest(Probe::new("one").with(needs_storage).on_enable(|host| {
        let stored = host.storage_get("last")?.expect("a value");
        Err(PluginError(String::from_utf8(stored).expect("text")))
    }));
    assert_eq!(bench.state("one"), faulted("failed while starting"));
}

#[test]
fn a_panic_while_a_plugin_is_dropped_stays_inside() {
    struct Bomb(Arc<AtomicBool>);
    impl Drop for Bomb {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
            panic!("{SECRET}");
        }
    }
    let dropped = Arc::new(AtomicBool::new(false));
    let bomb = Bomb(Arc::clone(&dropped));
    let bench = Bench::new();
    bench.start(Probe::new("one").on_message(move |_, _| {
        let _held = &bomb;
        Ok(Verdict::Pass)
    }));
    drop(bench);
    assert!(dropped.load(Ordering::SeqCst));
}

/// Panics when it is dropped, and also when it is asked for its manifest without one.
struct Volatile(Option<Manifest>);

impl Plugin for Volatile {
    fn manifest(&self) -> &Manifest {
        self.0.as_ref().expect(SECRET)
    }
}

impl Drop for Volatile {
    fn drop(&mut self) {
        panic!("{SECRET}");
    }
}

#[test]
fn a_refused_plugin_that_panics_when_dropped_does_not_reach_the_caller() {
    let bench = Bench::new();
    bench.start(Probe::appending("one"));
    let register = |manifest| {
        let plugin = Box::new(Volatile(manifest));
        catch_unwind(AssertUnwindSafe(|| {
            bench.engine.register(plugin, Origin::ThirdParty)
        }))
        .map_err(|_| "a panic came out")
    };
    assert_eq!(
        register(Some(Probe::new("one").manifest.clone())),
        Ok(Err(RegisterError::Taken(plugin_id("one"))))
    );
    assert_eq!(register(None), Ok(Err(RegisterError::NoManifest)));
    assert_eq!(bench.send("a"), Some("a one".to_owned()));
}

#[test]
fn a_plugin_may_panic_when_dropped_while_the_caller_is_panicking() {
    let bench = Bench::new();
    let manifest = Probe::new("one").manifest.clone();
    bench
        .engine
        .register(Box::new(Volatile(Some(manifest))), Origin::BuiltIn)
        .expect("registered");
    let result = catch_unwind(AssertUnwindSafe(move || {
        let _dropped_by_the_panic = bench;
        std::panic::panic_any("the caller's own");
    }));
    let payload = result.expect_err("the caller panicked");
    assert_eq!(payload.downcast_ref(), Some(&"the caller's own"));
}
