#[path = "../tests/guests/mod.rs"]
pub mod guests;
use lyracord_core::engine::{Outcome, PluginState};
use std::{fs, path::Path, time::Instant};

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/rust-guest");
    let mut failures = Vec::new();
    for kind in ["json", "unicode", "lite", "table"] {
        let tmp = tempfile::tempdir().unwrap();
        let plugins = tmp.path().join("plugins");
        let dir = plugins.join("rust-guest");
        fs::create_dir_all(&dir).unwrap();
        fs::copy(root.join("plugin.toml"), dir.join("plugin.toml")).unwrap();
        let size = fs::copy(
            root.join("workloads").join(format!("{kind}.wasm")),
            dir.join("plugin.wasm"),
        )
        .unwrap();
        let total_start = Instant::now();
        let candidates = guests::load(&guests::sandbox(), &plugins);
        let start = Instant::now();
        let (engine, _) = guests::start(tmp.path(), candidates);
        let activation = start.elapsed();
        let total = total_start.elapsed();
        let initial = engine.plugins()[0].state.clone();
        let mut event = guests::event();
        let suffix = " https://fixture.eu Ω\"";
        event.text = format!("\"{}{suffix}", "a".repeat(3999 - suffix.chars().count()));
        assert_eq!(event.text.chars().count(), 4000);
        let start = Instant::now();
        let result = engine.deliver(event);
        let dispatch = start.elapsed();
        let final_state = &engine.plugins()[0].state;
        let edited = matches!(result,Outcome::Continue(e) if e.text=="edited");
        println!(
            "{kind} bytes={size} total_startup={total:?} activation={activation:?} initial={initial:?} dispatch={dispatch:?} final={final_state:?} edited={edited}"
        );
        if initial != PluginState::Enabled || *final_state != PluginState::Enabled || !edited {
            failures.push(kind);
        }
    }
    assert!(failures.is_empty(), "failed workloads: {failures:?}");
}
