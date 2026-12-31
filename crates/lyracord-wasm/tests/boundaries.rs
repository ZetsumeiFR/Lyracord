#[path = "guests/admission.rs"]
mod admission;
mod guests;
#[path = "guests/links.rs"]
mod links;
use lyracord_api::{ChannelId, Typing, UploadName};
use lyracord_core::engine::{Outcome, PluginState};
use std::{
    fs,
    time::{Duration, Instant},
};

#[test]
fn traps_growth_recursion_and_bad_canonical_values_fault_only_the_guest() {
    let sandbox = guests::sandbox();
    for body in [
        "unreachable",
        "i32.const 257 memory.grow drop",
        "ref.null func i32.const 1024 table.grow drop",
        "call $recurse drop",
        "i32.const 64 i32.const 255 i32.store8",
        "i32.const 16 i32.const 0 i32.store i32.const 20 i32.const 1 i32.store i32.const 24 i32.const 0 i32.store i32.const 28 i32.const 2147483647 i32.store i32.const 16 return",
        "i32.const 2 memory.grow drop i32.const 16 i32.const 0 i32.store i32.const 20 i32.const 1 i32.store i32.const 28 i32.const 65537 i32.store i32.const 16 return",
    ] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("plugins");
        guests::write(&dir, "guest", ("@MESSAGE@", body));
        let (engine, _) = guests::start(tmp.path(), guests::load(&sandbox, &dir));
        assert_eq!(engine.plugins()[0].state, PluginState::Enabled);
        assert_eq!(
            engine.deliver(guests::event()),
            Outcome::Continue(guests::event())
        );
        assert!(
            matches!(engine.plugins()[0].state, PluginState::Faulted { .. }),
            "{body}"
        );
    }
}

#[test]
fn endless_guest_and_import_loops_are_bounded_at_each_entry() {
    let sandbox = guests::sandbox();
    for point in [
        "MANIFEST_BODY",
        "ENABLE",
        "DISABLE",
        "CHANGED",
        "MESSAGE",
        "UPLOAD",
        "TYPING",
    ] {
        for body in [
            "(loop $l br $l)",
            "(loop $l i32.const 64 i32.const 6 call $log br $l)",
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().join("plugins");
            let marker = format!("@{point}@");
            guests::write(&dir, "guest", (&marker, body));
            let guest = sandbox.discover(dir).unwrap().recv().unwrap().1.unwrap();
            let id = guest.manifest().id.clone();
            let (engine, settings) = guests::start(tmp.path(), vec![guest]);
            let elapsed = match point {
                "MANIFEST_BODY" | "ENABLE" => {
                    // First activation also compiles. Time the same failing guest entry
                    // on a fresh instance, after its checked bytecode has been cached.
                    assert!(matches!(
                        engine.plugins()[0].state,
                        PluginState::Faulted { .. }
                    ));
                    engine
                        .update_settings(|| {
                            settings
                                .update(|e| {
                                    e.set_wanted(&id, false);
                                    Ok(())
                                })
                                .map(|l| l.settings)
                        })
                        .unwrap();
                    let on = settings
                        .update(|e| {
                            e.set_wanted(&id, true);
                            Ok(())
                        })
                        .unwrap()
                        .settings;
                    let now = Instant::now();
                    engine.update_settings(|| Ok::<_, ()>(on)).unwrap();
                    now.elapsed()
                }
                "DISABLE" | "CHANGED" => {
                    let saved = settings
                        .update(|e| {
                            if point == "DISABLE" {
                                e.set_wanted(&id, false)
                            } else {
                                e.set_value(
                                    &engine.plugins()[0].manifest,
                                    &"flag".parse().unwrap(),
                                    lyracord_api::SettingValue::Bool(true),
                                )?;
                            }
                            Ok(())
                        })
                        .unwrap()
                        .settings;
                    let now = Instant::now();
                    engine.update_settings(|| Ok::<_, ()>(saved)).unwrap();
                    now.elapsed()
                }
                "MESSAGE" => {
                    let now = Instant::now();
                    engine.deliver(guests::event());
                    now.elapsed()
                }
                "UPLOAD" => {
                    let now = Instant::now();
                    engine.deliver(UploadName {
                        name: "fixture".into(),
                    });
                    now.elapsed()
                }
                "TYPING" => {
                    let now = Instant::now();
                    engine.deliver(Typing {
                        channel: ChannelId(1),
                    });
                    now.elapsed()
                }
                _ => unreachable!(),
            };
            // Only activation uses the one-second clock. Allow delivery of
            // that interrupt; event and ordinary lifecycle bounds stay unchanged.
            let bound = if matches!(point, "MANIFEST_BODY" | "ENABLE") {
                Duration::from_millis(1100)
            } else {
                Duration::from_millis(100)
            };
            assert!(elapsed < bound, "{point}: {elapsed:?}");
            assert!(
                matches!(engine.plugins()[0].state, PluginState::Faulted { .. }),
                "{point}: {:?}",
                engine.plugins()[0].state
            );
        }
    }
}

#[test]
fn rust_component_runs_after_consent() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    let guest = dir.join("rust-guest");
    fs::create_dir_all(&guest).unwrap();
    fs::write(
        guest.join("plugin.toml"),
        include_bytes!("rust-guest/plugin.toml"),
    )
    .unwrap();
    fs::write(
        guest.join("plugin.wasm"),
        include_bytes!("rust-guest/plugin.wasm"),
    )
    .unwrap();
    let (engine, _) = guests::start(tmp.path(), guests::load(&guests::sandbox(), &dir));
    assert_eq!(engine.plugins()[0].state, PluginState::Enabled);
    assert!(matches!(engine.deliver(guests::event()),Outcome::Continue(e) if e.text=="edited"));
}

#[test]
fn component_start_cannot_run_past_the_guest_budget() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    guests::write(
        &dir,
        "guest",
        (
            "(table 1 funcref)",
            "(table 1 funcref) (func $startup (loop $l br $l)) (start $startup)",
        ),
    );
    let (engine, _) = guests::start(tmp.path(), guests::load(&guests::sandbox(), &dir));
    assert!(matches!(
        engine.plugins()[0].state,
        PluginState::Faulted { .. }
    ));
}

#[test]
fn broken_folders_are_isolated_and_links_are_not_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for id in [
        "good",
        "bad-version",
        "bad-wasm",
        "bad-toml",
        "bad-id",
        "bad-component",
        "bad-permission",
        "linked",
        "unknown",
        "wasi",
    ] {
        let change = match id {
            "unknown" => ("lyracord:plugin/host@1.0.0", "foreign:plugin/host@1.0.0"),
            "wasi" => ("lyracord:plugin/host@1.0.0", "wasi:filesystem/types@0.2.0"),
            _ => ("@ENABLE@", ""),
        };
        guests::write(dir, id, change);
        let toml = dir.join(id).join("plugin.toml");
        let wasm = dir.join(id).join("plugin.wasm");
        let text = fs::read_to_string(&toml).unwrap();
        match id {
            "bad-version" => fs::write(
                toml,
                format!("new-field = true\n{}", text.replacen("1.0.0", "2.0.0", 1)),
            )
            .unwrap(),
            "bad-id" => fs::write(toml, text.replace("bad-id", "good")).unwrap(),
            "bad-component" => fs::write(toml, text.replace("Fixture", "different")).unwrap(),
            "bad-wasm" => fs::write(wasm, b"invalid").unwrap(),
            "bad-toml" => fs::write(toml, "bad = [").unwrap(),
            "bad-permission" => fs::write(toml, text.replace("typing", "telemetry")).unwrap(),
            "linked" => {
                fs::remove_file(&wasm).unwrap();
                std::os::unix::fs::symlink(dir.join("good/plugin.wasm"), wasm).unwrap();
            }
            _ => {}
        }
    }
    let found = guests::sandbox()
        .discover(dir.into())
        .unwrap()
        .into_iter()
        .collect::<Vec<_>>();
    assert_eq!(found.len(), 10);
    for (id, result) in found {
        let id = id.unwrap();
        if matches!(
            id.as_str(),
            "good" | "bad-wasm" | "unknown" | "wasi" | "bad-component"
        ) {
            let (engine, _) = guests::start(tmp.path(), vec![result.unwrap()]);
            assert_eq!(
                engine.plugins()[0].state == PluginState::Enabled,
                id.as_str() == "good"
            );
        } else if id.as_str() == "bad-version" {
            assert!(matches!(result, Err(lyracord_wasm::SandboxError::Version)));
        } else {
            assert!(result.is_err());
        }
    }
}
