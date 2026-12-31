//! How long a small message takes through 1 and 32 plugins. Every plugin has to keep its real
//! deadline, so run it on a computer that has nothing else to do.
#[path = "../tests/guests/mod.rs"]
pub mod guests;
use lyracord_core::engine::{Outcome, PluginState};
use std::time::Instant;

fn main() {
    for count in [1, 32] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("plugins");
        for i in 0..count {
            guests::write(&dir, &format!("guest-{i:02}"), ("@ENABLE@", ""));
        }
        let (engine, _) = guests::start(tmp.path(), guests::load(&guests::sandbox(), &dir));
        let mut times = Vec::new();
        for _ in 0..101 {
            let event = guests::event();
            let start = Instant::now();
            let outcome = engine.deliver(event);
            times.push(start.elapsed());
            assert!(matches!(outcome,Outcome::Continue(e) if e.text=="edited"));
        }
        assert!(
            engine
                .plugins()
                .iter()
                .all(|p| p.state == PluginState::Enabled)
        );
        times.sort();
        println!(
            "{count} plugin(s), 101 deliveries: median {:?}, p95 {:?}, max {:?}",
            times[50], times[95], times[100]
        );
    }
}
