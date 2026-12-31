//! What a plugin can still do after a permission was taken back: host calls and lifecycle steps.

use lyracord_api::SettingValue;

use super::*;

#[test]
fn restarting_the_same_file_does_not_restore_an_old_start_ticket() {
    let bench = Bench::new();
    let weak = bench.engine.downgrade();
    let id = plugin_id("one");
    let callback_id = id.clone();
    let hash = [8; 32];
    let mut previous = None;
    let guest = Probe::new("one").on_enable(move |_| {
        let current = weak.component_start(&callback_id, hash).unwrap();
        assert!(current.admit());
        if let Some(old) = previous.replace(current) {
            assert!(!old.admit());
        }
        Ok(())
    });
    let permissions = guest.manifest.permissions.clone();
    bench.add(guest, Origin::Component(hash));
    bench.change(|e| {
        e.consent_component(&id, hash, &permissions);
        e.set_wanted(&id, true);
    });
    assert_eq!(bench.state("one"), PluginState::Enabled);
    bench.want("one", false);
    bench.want("one", true);
    assert_eq!(bench.state("one"), PluginState::Enabled);
}

#[test]
fn withdrawn_component_start_cannot_publish_its_old_failure() {
    let bench = Arc::new(Bench::new());
    let (pause, go, inside) = gate();
    let pause = Mutex::new(pause);
    let guest = Probe::new("one").on_enable(move |_| {
        pause.lock().unwrap().pass();
        Err(PluginError("stale".into()))
    });
    let m = guest.manifest.clone();
    let hash = [7; 32];
    bench.add(guest, Origin::Component(hash));
    let other = bench.clone();
    let id = m.id.clone();
    let done = aside(move || {
        other.change(|e| {
            e.consent_component(&id, hash, &m.permissions);
            e.set_wanted(&id, true);
        })
    });
    inside.recv_timeout(HANG).unwrap();
    bench.change(|e| e.revoke_permissions(&m.id));
    go.send(()).unwrap();
    done.recv_timeout(HANG).unwrap();
    assert!(
        matches!(bench.state("one"),PluginState::Unavailable{reason} if reason.contains("consent"))
    );
}

#[test]
fn component_settings_and_logs_close_after_digest_withdrawal() {
    let memory = Memory::default();
    let lines = memory.lines.clone();
    let bench = Bench::with(memory);
    let calls = Journal::default();
    let seen = calls.clone();
    let guest = Probe::new("one").on_disable(move |host| {
        seen.add(if host.setting(&speed()).is_err() {
            "refused"
        } else {
            "returned"
        });
        host.log(LogLevel::Info, "fixture");
        Ok(())
    });
    let id = guest.manifest.id.clone();
    let hash = [1; 32];
    let permissions = guest.manifest.permissions.clone();
    bench.add(guest, Origin::Component(hash));
    bench.change(|edit| {
        edit.consent_component(&id, hash, &permissions);
        edit.set_wanted(&id, true);
    });
    bench.change(|edit| edit.consent_component(&id, [2; 32], &permissions));
    assert_eq!(
        (calls.take(), lines.take()),
        (vec!["refused".to_owned()], vec![])
    );
}

#[test]
fn a_value_read_while_the_permission_goes_away_is_not_handed_over() {
    let memory = Memory::default();
    *memory.value.lock().expect("value") = Some(SECRET.into());
    let on_read = Arc::clone(&memory.on_read);
    let bench = Arc::new(Bench::with(memory));
    let journal = Journal::default();
    let seen = journal.clone();
    bench.start_guest(
        Probe::new("a")
            .with(needs_storage)
            .on_message(move |host, _| {
                seen.add(format!("{:?}", host.storage_get("key")));
                Ok(Verdict::Pass)
            }),
    );
    let inner = Arc::clone(&bench);
    *on_read.lock().expect("hook") = Some(Box::new(move || {
        inner.change(|edit| edit.revoke_permissions(&plugin_id("a")));
    }));
    bench.send("x");
    assert_eq!(journal.take(), ["Err(PermissionDenied(Storage))"]);
}

#[test]
fn starting_stopping_and_new_settings_find_the_storage_closed_after_a_withdrawal() {
    fn storage(host: &dyn Host) -> String {
        let results = [
            host.storage_get("key").map(drop),
            host.storage_set("key", b"value"),
            host.storage_remove("key"),
        ];
        let denied = Err(HostError::PermissionDenied(Permission::Storage));
        let closed = results.iter().filter(|one| **one == denied).count();
        format!("{closed} of 3 denied")
    }
    // The permission goes away while the plugin starts, or while it reads new settings.
    for while_starting in [true, false] {
        let bench = Arc::new(Bench::new());
        let journal = Journal::default();
        let (gate, go, arrived) = gate();
        let gate = Mutex::new(gate);
        let hook = |name: &'static str, gate: Option<Mutex<Gate>>| {
            let journal = journal.clone();
            move |host: &dyn Host| {
                if let Some(gate) = &gate {
                    gate.lock().expect("gate").pass();
                }
                journal.add(format!("{name}: {}", storage(host)));
                Ok(())
            }
        };
        let (at_start, at_settings) = if while_starting {
            (Some(gate), None)
        } else {
            (None, Some(gate))
        };
        let guest = Probe::new("a")
            .with(needs_storage)
            .on_enable(hook("start", at_start))
            .on_settings(hook("settings", at_settings))
            .on_disable(hook("stop", None));
        let manifest = guest.manifest.clone();
        let user = Arc::clone(&bench);
        let changes = aside(move || {
            user.start_guest(guest);
            user.change(|edit| {
                edit.set_value(&manifest, &speed(), SettingValue::Integer(1))
                    .expect("allowed");
            });
        });
        arrived.recv_timeout(HANG).expect("in the call");
        bench.change(|edit| edit.revoke_permissions(&plugin_id("a")));
        go.send(()).expect("still in the call");
        changes.recv_timeout(HANG).expect("the changes end");
        let expected: &[&str] = if while_starting {
            &["start: 3 of 3 denied", "stop: 3 of 3 denied"]
        } else {
            &[
                "start: 0 of 3 denied",
                "settings: 3 of 3 denied",
                "stop: 3 of 3 denied",
            ]
        };
        assert_eq!(journal.take(), expected);
    }
}

#[test]
fn a_step_that_was_due_is_not_made_after_a_withdrawal() {
    let bench = Bench::new();
    let journal = Journal::default();
    let (gate, go, arrived) = gate();
    let seen = journal.clone();
    let guest = gated("a", gate, late)
        .journaled(&journal)
        .on_settings(move |_| {
            seen.add("a new settings");
            Ok(())
        });
    let manifest = guest.manifest.clone();
    bench.start_guest(guest);
    let first = send_aside(&bench, "x");
    arrived.recv_timeout(HANG).expect("in the call");
    // The plugin is to hear of new settings, then to start again, and in the end neither.
    bench.change(|edit| {
        edit.set_value(&manifest, &speed(), SettingValue::Integer(1))
            .expect("allowed");
    });
    bench.want("a", false);
    bench.want("a", true);
    bench.change(|edit| edit.revoke_permissions(&plugin_id("a")));
    go.send(()).expect("still in the call");
    assert_eq!(first.recv_timeout(HANG), Ok(Some("x".to_owned())));
    assert_eq!(journal.take(), ["a on", "a off"]);
}
