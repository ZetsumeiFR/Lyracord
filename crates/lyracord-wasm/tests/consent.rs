mod guests;
#[test]
fn rejected_storage_mutation_also_redacts_the_next_log() {
    use lyracord_core::engine::Engine;
    use lyracord_wasm::PluginServices;
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    guests::write_permissions(
        &dir,
        "guest",
        (
            "@ENABLE@",
            "i32.const 64 i32.const 6 i32.const 64 i32.const 6 call $set i32.eqz if unreachable end i32.const 64 i32.const 6 call $log",
        ),
        true,
    );
    let id = "guest".parse().unwrap();
    // Preload a full account. The rejected write must not schedule a save;
    // observing the redacted line must never depend on a disk flush.
    let storage = tmp.path().join("storage");
    fs::create_dir(&storage).unwrap();
    let account = std::collections::BTreeMap::from([("k", vec![0u8; 1024 * 1024 - 1])]);
    fs::write(storage.join("guest"), serde_json::to_vec(&account).unwrap()).unwrap();
    let svc = PluginServices::open(&storage, [&id]).unwrap();
    assert!(svc.failed_saves().is_empty());
    let (engine, _) = guests::start_with_engine(
        tmp.path(),
        guests::load(&guests::sandbox(), &dir),
        Engine::new(svc.clone()),
    );
    assert_eq!(engine.plugins()[0].state, PluginState::Enabled);
    let logs = svc.take_logs();
    assert_eq!(logs.len(), 1);
    assert_eq!(
        logs[0].text,
        "(text withheld, this plugin has seen private data)"
    );
    svc.flush(std::time::Duration::ZERO).unwrap();
}
#[test]
fn loaded_component_keeps_the_hashed_bytes_and_replacement_needs_new_consent() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    let sandbox = guests::sandbox();
    guests::write(&dir, "guest", ("@ENABLE@", ""));
    let first = guests::load(&sandbox, &dir);
    guests::write(&dir, "guest", ("@MESSAGE@", "unreachable"));
    let (engine, store) = guests::start(tmp.path(), first);
    assert!(matches!(engine.deliver(guests::event()),Outcome::Continue(e) if e.text=="edited"));
    let newer = guests::load(&sandbox, &dir).pop().unwrap();
    let svc =
        lyracord_wasm::PluginServices::open(&tmp.path().join("store"), [&newer.manifest().id])
            .unwrap();
    let other = lyracord_core::engine::Engine::new(svc);
    other.set_ready_sites(lyracord_api::SiteId::ALL.into());
    other
        .update_settings(|| store.load().map(|l| l.settings))
        .unwrap();
    newer.register(&other).unwrap().join().unwrap().unwrap();
    assert!(matches!(
        other.plugins()[0].state,
        PluginState::Unavailable { .. }
    ));
}
#[test]
fn storage_import_is_denied_without_manifest_permission() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    let set =
        "i32.const 64 i32.const 6 i32.const 64 i32.const 6 call $set i32.eqz if unreachable end";
    guests::write(&dir, "guest", ("@MESSAGE@", set));
    let (engine, _) = guests::start(tmp.path(), guests::load(&guests::sandbox(), &dir));
    assert!(matches!(engine.deliver(guests::event()),Outcome::Continue(e) if e.text=="edited"));
    assert_eq!(engine.plugins()[0].state, PluginState::Enabled);
}
use lyracord_api::Permission;
use lyracord_core::{
    engine::{Outcome, PluginState},
    settings::SettingsStore,
};
use std::fs;

#[test]
fn grants_are_by_file_and_recovery_clears_the_digest() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    let sandbox = guests::sandbox();
    guests::write(&dir, "guest", ("@ENABLE@", ""));
    let mut plugins = guests::load(&sandbox, &dir);
    let guest = plugins.pop().unwrap();
    let hash = guest.sha256();
    let id = guest.manifest().id.clone();
    let required = guest.manifest().permissions.clone();
    let (engine, store) = guests::start(tmp.path(), vec![guest]);
    assert_eq!(engine.plugins()[0].state, PluginState::Enabled);
    let mut fewer = required.clone();
    fewer.remove(&Permission::MessageSend);
    engine
        .update_settings(|| {
            store
                .update(|e| {
                    e.consent_component(&id, hash, &fewer);
                    Ok(())
                })
                .map(|l| l.settings)
        })
        .unwrap();
    assert!(matches!(
        engine.plugins()[0].state,
        PluginState::Unavailable { .. }
    ));
    assert_eq!(
        engine.deliver(guests::event()),
        Outcome::Continue(guests::event())
    );
    guests::write(&dir, "guest", ("@ENABLE@", "nop"));
    let newer = guests::load(&sandbox, &dir).pop().unwrap();
    assert_ne!(hash, newer.sha256());
    engine
        .update_settings(|| {
            store
                .update(|e| {
                    e.consent_component(&id, newer.sha256(), &required);
                    Ok(())
                })
                .map(|l| l.settings)
        })
        .unwrap();
    assert!(matches!(
        engine.plugins()[0].state,
        PluginState::Unavailable { .. }
    ));
    // Both the backup and the main file had grants before the main file was damaged.
    fs::write(store.folder().join("settings.json"), b"broken").unwrap();
    let recovered = SettingsStore::new(store.folder()).load().unwrap();
    assert!(recovered.recovery.is_some());
    assert_eq!(recovered.settings.wasm_sha256(&id), None);
    assert!(recovered.settings.granted(&id).is_empty());
}

#[test]
fn duplicate_id_rejected_and_33rd_component_cannot_start() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    let sandbox = guests::sandbox();
    guests::write(&dir, "guest-00", ("@ENABLE@", ""));
    let duplicate = guests::load(&sandbox, &dir).pop().unwrap();
    for i in 1..33 {
        guests::write(&dir, &format!("guest-{i:02}"), ("@ENABLE@", ""));
    }
    let plugins = guests::load(&sandbox, &dir);
    let (engine, _) = guests::start(tmp.path(), plugins);
    assert!(
        duplicate
            .register(&engine)
            .unwrap()
            .join()
            .unwrap()
            .is_err()
    );
    let infos = engine.plugins();
    assert_eq!(
        infos
            .iter()
            .filter(|p| p.state == PluginState::Enabled)
            .count(),
        32
    );
    let PluginState::Faulted { reason } = &infos[32].state else {
        panic!("{:?}", infos[32].state);
    };
    // Trying again or asking the author would not help.
    let told = lyracord_wasm::failure_with_next_step(reason);
    assert!(told.contains("Turn off another one"), "{told}");
    assert!(!told.contains("tell its author"), "{told}");
}

/// The measurement is `benches/pipeline.rs`. On a busy computer a plugin can miss its real
/// deadline; that is the only thing that may keep one from running to the end.
#[test]
fn every_plugin_in_a_long_chain_answers_every_message_or_was_late() {
    for count in [1, 32] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("plugins");
        for i in 0..count {
            guests::write(&dir, &format!("guest-{i:02}"), ("@ENABLE@", ""));
        }
        let plugins = guests::load(&guests::sandbox(), &dir);
        let services = lyracord_wasm::PluginServices::open(
            &tmp.path().join("store"),
            plugins.iter().map(|p| &p.manifest().id),
        )
        .unwrap();
        // Made-up messages only, so the reasons can be read.
        let engine = lyracord_core::engine::Engine::revealing_private_text(services);
        let (engine, _) = guests::start_with_engine(tmp.path(), plugins, engine);
        for _ in 0..101 {
            let outcome = engine.deliver(guests::event());
            let mut running = 0;
            for plugin in engine.plugins() {
                match plugin.state {
                    PluginState::Enabled => running += 1,
                    PluginState::Faulted { reason } => {
                        assert!(reason.contains(lyracord_wasm::RAN_TOO_LONG), "{reason}");
                    }
                    other => panic!("{other:?}"),
                }
            }
            // One that still runs has answered this message.
            assert!(running == 0 || matches!(outcome, Outcome::Continue(e) if e.text == "edited"));
        }
        assert_eq!(engine.plugins().len(), count);
    }
}
