use std::sync::Barrier;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::*;

#[test]
fn two_calls_into_one_plugin_never_overlap_and_no_event_is_lost() {
    const THREADS: usize = 8;
    const EACH: usize = 50;
    let bench = Bench::new();
    let inside = AtomicBool::new(false);
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    bench.start(Probe::new("a").on_message(move |_, event| {
        assert!(!inside.swap(true, Ordering::SeqCst), "two calls at once");
        thread::yield_now();
        counted.fetch_add(1, Ordering::SeqCst);
        inside.store(false, Ordering::SeqCst);
        Ok(Verdict::Replace(event.text.clone() + "!"))
    }));
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                for _ in 0..EACH {
                    assert_eq!(bench.send("x"), Some("x!".to_owned()));
                }
            });
        }
    });
    assert_eq!(calls.load(Ordering::SeqCst), THREADS * EACH);
    assert_eq!(bench.state("a"), PluginState::Enabled);
}

#[test]
fn an_event_does_not_wait_for_a_busy_plugin_that_would_not_get_it() {
    let bench = Bench::new();
    let (gate, go, arrived) = gate();
    bench.start(gated("a", gate, late).with(|manifest| {
        manifest.permissions = [Permission::MessageSend].into();
    }));
    let first = send_aside(&bench, "x");
    arrived.recv_timeout(HANG).expect("in the call");
    let engine = bench.engine.clone();
    let edit = MessageSend {
        kind: MessageKind::Edit,
        ..message("y")
    };
    let second = aside(move || text_of(engine.deliver(edit)));
    assert_eq!(second.recv_timeout(HANG), Ok(Some("y".to_owned())));
    go.send(()).expect("still in the call");
    assert_eq!(first.recv_timeout(HANG), Ok(Some("late".to_owned())));
}

#[test]
fn the_caller_can_go_on_with_the_last_answer_while_a_plugin_is_still_busy() {
    let bench = Bench::new();
    let (gate, go, arrived) = gate();
    let journal = Journal::default();
    let seen = journal.clone();
    bench.start(Probe::appending("a"));
    bench.start(gated("b", gate, late));
    bench.start(Probe::new("c").on_message(move |_, _| {
        seen.add("c was asked");
        Ok(Verdict::Pass)
    }));
    let (delivery, pending) = bench.engine.begin(message("x"));
    let worker = aside(move || delivery.run());
    arrived.recv_timeout(HANG).expect("in the call");
    assert_eq!(text_of(pending.finish()), Some("x a".to_owned()));

    go.send(()).expect("still in the call");
    worker.recv_timeout(HANG).expect("the worker ends");
    assert_eq!(bench.state("b"), PluginState::Enabled);
    assert_eq!(journal.take(), [""; 0], "asked after the caller went on");
}

#[test]
fn a_late_plugin_can_be_faulted_and_holds_nobody_up() {
    let bench = Bench::new();
    let (gate, go, arrived) = gate();
    let mut gate = Some(gate);
    let (pass, passed) = channel();
    bench.start(Probe::new("a").on_message(move |_, event| {
        pass.send(()).expect("the test listens");
        Ok(Verdict::Replace(event.text.clone() + " a"))
    }));
    bench.start(Probe::new("b").on_message(move |_, _| {
        if let Some(gate) = gate.take() {
            gate.pass();
        }
        late()
    }));
    let (delivery, pending) = bench.engine.begin(message("x"));
    let worker = aside(move || delivery.run());
    arrived.recv_timeout(HANG).expect("in the call");
    // Several, so that some are surely waiting for "b" when it is given up.
    let waiting: Vec<_> = (0..16).map(|_| send_aside(&bench, "y")).collect();
    for _ in 0..=waiting.len() {
        passed.recv_timeout(HANG).expect("on the way to b");
    }

    assert_eq!(text_of(pending.fault_late()), Some("x a".to_owned()));
    let fault = faulted("did not answer in time while handling a message");
    assert_eq!(bench.state("b"), fault);
    for one in waiting {
        assert_eq!(one.recv_timeout(HANG), Ok(Some("y a".to_owned())));
    }

    // It cannot start again before it lets go, and then it does.
    bench.want("b", false);
    bench.want("b", true);
    assert_eq!(bench.state("b"), fault);
    go.send(()).expect("still in the call");
    worker.recv_timeout(HANG).expect("the worker ends");
    assert_eq!(bench.state("b"), PluginState::Enabled);
    assert_eq!(bench.send("z"), Some("late".to_owned()));
}

#[test]
fn a_plugin_that_answered_in_time_is_not_faulted_as_late() {
    let bench = Bench::new();
    bench.start(Probe::appending("a"));
    let (delivery, pending) = bench.engine.begin(message("x"));
    delivery.run();
    assert_eq!(text_of(pending.fault_late()), Some("x a".to_owned()));
    assert_eq!(bench.state("a"), PluginState::Enabled);

    let (delivery, pending) = bench.engine.begin(message("x"));
    assert_eq!(text_of(pending.fault_late()), Some("x".to_owned()));
    delivery.run();
    assert_eq!(bench.state("a"), PluginState::Enabled);
}

#[test]
fn a_host_call_that_comes_back_to_the_engine_does_not_deadlock() {
    let memory = Memory::default();
    let on_read = Arc::clone(&memory.on_read);
    let bench = Arc::new(Bench::with(memory));
    let journal = Journal::default();
    bench.start(
        Probe::new("a")
            .journaled(&journal)
            .with(|manifest| {
                manifest.permissions.insert(Permission::Storage);
            })
            .on_message(|host, _| {
                host.storage_get("key")?;
                late()
            }),
    );
    bench.start(Probe::appending("b"));
    let (inner, seen) = (Arc::clone(&bench), journal.clone());
    *on_read.lock().expect("hook") = Some(Box::new(move || {
        // "a" is busy with the outer message, on this very thread.
        seen.add(inner.send("inner").expect("not blocked"));
        inner.want("a", false);
        seen.add(format!("{:?}", inner.state("a")));
    }));
    let outer = send_aside(&bench, "outer");
    assert_eq!(outer.recv_timeout(HANG), Ok(Some("outer b".to_owned())));
    assert_eq!(journal.take(), ["a on", "inner b", "Disabling", "a off"]);
}

#[test]
fn two_busy_plugins_that_send_events_to_each_other_do_not_deadlock() {
    let bench = Bench::new();
    let both = Arc::new(Barrier::new(2));
    let (inside, entered) = channel();
    for id in ["a", "b"] {
        let (engine, both, inside) = (bench.engine.clone(), Arc::clone(&both), inside.clone());
        bench.start(Probe::new(id).on_message(move |_, event| {
            if event.text != id {
                return Ok(Verdict::Pass);
            }
            inside.send(()).expect("the test listens");
            both.wait();
            let inner = text_of(engine.deliver(message("inner"))).expect("not blocked");
            both.wait();
            Ok(Verdict::Replace(inner))
        }));
    }
    let second = send_aside(&bench, "b");
    entered.recv_timeout(HANG).expect("b is busy");
    let first = send_aside(&bench, "a");
    for one in [first, second] {
        assert_eq!(one.recv_timeout(HANG), Ok(Some("inner".to_owned())));
    }
}

#[test]
fn an_older_read_of_the_settings_cannot_replace_a_newer_one() {
    let bench = Arc::new(Bench::new());
    let id = plugin_id("guest");
    bench.add(Probe::appending("guest"), Origin::ThirdParty);
    bench.change(|edit| {
        edit.set_wanted(&id, true);
        edit.grant(&id, &Permission::ALL.into());
    });
    let (gate, go, arrived) = gate();
    let reader = Arc::clone(&bench);
    let older = aside(move || {
        reader.engine.update_settings(|| {
            let settings = reader.store.load().map(|loaded| loaded.settings);
            let others = reader.engine.shared.reading.take(Duration::ZERO);
            assert!(others.is_none(), "another read could come in between");
            gate.pass();
            settings.map_err(drop)
        })
    });
    arrived.recv_timeout(HANG).expect("read the old settings");
    bench
        .store
        .update(|edit| {
            edit.revoke_permissions(&id);
            Ok(())
        })
        .expect("saved");
    let (reader, (asking, asked)) = (Arc::clone(&bench), channel());
    let newer = aside(move || {
        asking.send(()).expect("the test listens");
        reader
            .engine
            .update_settings(|| reader.store.load().map(|loaded| loaded.settings))
            .map_err(drop)
    });
    asked
        .recv_timeout(HANG)
        .expect("the newer read is on its way");
    go.send(()).expect("the older read waits");
    assert_eq!(older.recv_timeout(HANG), Ok(Ok(())));
    assert_eq!(newer.recv_timeout(HANG), Ok(Ok(())));
    assert_eq!(bench.send("x"), Some("x".to_owned()));
}
