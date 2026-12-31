//! What a guest or its author gets to know at a limit.
mod guests;
use lyracord_core::engine::{Engine, PluginState, Services};
use lyracord_wasm::{PluginServices, RAN_TOO_LONG};

/// Starts one guest with storage and shows every text, like `lyracord plugin check`.
fn start(change: (&str, &str)) -> (Engine, PluginServices, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    guests::write_permissions(&dir, "guest", change, true);
    let services =
        PluginServices::open(&tmp.path().join("store"), [&"guest".parse().unwrap()]).unwrap();
    let (engine, _) = guests::start_with_engine(
        tmp.path(),
        guests::load(&guests::sandbox(), &dir),
        Engine::revealing_private_text(services.clone()),
    );
    (engine, services, tmp)
}

fn fault(engine: &Engine) -> String {
    match &engine.plugins()[0].state {
        PluginState::Faulted { reason } => reason.clone(),
        other => panic!("not faulted: {other:?}"),
    }
}

#[test]
fn storing_more_than_64_kib_is_answered_with_an_error() {
    // The key takes 6 of the 65,536 bytes.
    for (length, refused) in [(65_530, 0), (65_531, 1), (15 * 1024 * 1024, 1)] {
        let body = format!(
            "i32.const 239 memory.grow drop
             i32.const 64 i32.const 6 i32.const 0 i32.const {length} call $set
             i32.const {refused} i32.ne if unreachable end"
        );
        let (engine, services, _dir) = start(("@ENABLE@", &body));
        assert_eq!(engine.plugins()[0].state, PluginState::Enabled, "{length}");
        let stored = services
            .storage_get(&"guest".parse().unwrap(), "edited")
            .unwrap();
        assert_eq!(stored.map(|v| v.len()), (refused == 0).then_some(length));
    }
}

#[test]
fn a_log_line_over_64_kib_leaves_the_plugin_running() {
    let (engine, services, _dir) = start((
        "@ENABLE@",
        "i32.const 2 memory.grow drop i32.const 65536 i32.const 65537 call $log",
    ));
    assert_eq!(engine.plugins()[0].state, PluginState::Enabled);
    assert_eq!(services.take_logs().len(), 1);
}

#[test]
fn the_reason_tells_a_loop_a_crash_and_missing_memory_apart() {
    // Starting has a whole second, so only the loop can reach a clock.
    for (point, body, expected) in [
        ("@ENABLE@", "(loop $forever br $forever)", RAN_TOO_LONG),
        ("@MESSAGE@", "(loop $forever br $forever)", RAN_TOO_LONG),
        ("@ENABLE@", "unreachable", "crashed"),
        (
            "@ENABLE@",
            "i32.const 257 memory.grow drop",
            "16 MiB of memory",
        ),
        ("@ENABLE@", "call $recurse drop", "256 KiB of stack"),
    ] {
        let (engine, _, _dir) = start((point, body));
        engine.deliver(guests::event());
        let reason = fault(&engine);
        assert!(reason.contains(expected), "{point} {body}: {reason}");
    }
    let (engine, _, _dir) = start((
        "@MESSAGE@",
        "i32.const 2 memory.grow drop i32.const 16 i32.const 0 i32.store
         i32.const 20 i32.const 1 i32.store i32.const 24 i32.const 65536 i32.store
         i32.const 28 i32.const 65537 i32.store i32.const 16 return",
    ));
    engine.deliver(guests::event());
    assert!(fault(&engine).contains("64 KiB"));
}
