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

#[test]
fn every_call_after_the_start_begins_with_the_full_event_allowance() {
    use lyracord_api::{ChannelId, Typing, UploadName};
    // Each message uses up some of the allowance.
    let f = Fixture::new((
        "@MESSAGE@",
        "(local $n i32) i32.const 5000 local.set $n (loop $work local.get $n i32.const 1 i32.sub local.tee $n br_if $work)",
    ));
    let fuel = Arc::new(Mutex::new(Vec::new()));
    let seen = fuel.clone();
    f.probe(move |point, sample| {
        if point == Point::Armed {
            let (left, deadline) = sample.unwrap();
            assert!(deadline > Instant::now() - Duration::from_secs(30));
            seen.lock().unwrap().push(left);
        }
    });
    f.candidate
        .register(&f.engine)
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
    for _ in 0..3 {
        f.engine.deliver(test_guests::event());
    }
    f.engine.deliver(UploadName {
        name: "fixture".into(),
    });
    f.engine.deliver(Typing {
        channel: ChannelId(1),
    });
    // A late plugin on a busy computer gets no more calls, but those it got were whole.
    let fuel = fuel.lock().unwrap();
    assert!(!fuel.is_empty());
    assert!(fuel.iter().all(|left| *left == 8_000_000), "{fuel:?}");
}
