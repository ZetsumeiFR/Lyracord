use super::*;
#[test]
fn core_start_manifest_and_enable_spend_one_fuel_allowance_and_deadline() {
    let f = Fixture::new((
        "(table 1 funcref)",
        "(table 1 funcref) (func $init (local i32) i32.const 256 local.set 0 (loop $work local.get 0 i32.const 1 i32.sub local.tee 0 br_if $work)) (start $init)",
    ));
    let samples = Arc::new(Mutex::new(Vec::new()));
    let trace = samples.clone();
    f.probe(move |point, b| {
        if matches!(
            point,
            Point::CoreStarted | Point::ManifestReturned | Point::Enabled
        ) {
            trace.lock().unwrap().push(b.unwrap())
        }
    });
    f.candidate
        .register(&f.engine)
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(f.engine.plugins()[0].state, PluginState::Enabled);
    let samples = samples.lock().unwrap();
    assert_eq!(samples.len(), 3);
    assert!(samples[0].0 < 16_000_000);
    for pair in samples.windows(2) {
        assert!(pair[1].0 < pair[0].0, "{samples:?}");
        assert_eq!(pair[1].1, pair[0].1);
    }
}
