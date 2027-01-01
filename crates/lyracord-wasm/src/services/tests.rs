use super::*;
use std::sync::mpsc::{channel, sync_channel};

#[test]
fn stalled_disk_never_owns_the_guest_lock_and_updates_coalesce() {
    let shared = Arc::new(Shared::default());
    let id: PluginId = "guest".parse().unwrap();
    shared.lock().accounts.insert(
        id.clone(),
        Account {
            values: Arc::default(),
            bytes: 0,
            queued: false,
            lines: VecDeque::new(),
        },
    );
    let service = PluginServices(Arc::new(Owner(
        shared.clone(),
        std::fs::File::open("/").unwrap(),
    )));
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    let set = "i32.const 64 i32.const 6 i32.const 64 i32.const 6 call $set if unreachable end";
    crate::test_guests::write_permissions(&dir, "guest", ("@MESSAGE@", set), true);
    let plugins = crate::test_guests::load(&crate::Sandbox::new().unwrap(), &dir);
    let (engine, _) = crate::test_guests::start_with_engine(
        tmp.path(),
        plugins,
        lyracord_core::engine::Engine::new(service.clone()),
    );
    let (started, observed) = channel();
    let (resume, wait) = sync_channel(0);
    let worker = thread::spawn(move || {
        write_pending(&shared, |_, snapshot| {
            started.send(snapshot["k"].clone()).unwrap();
            wait.recv().unwrap();
            Ok(())
        })
    });
    service.storage_set(&id, "k", b"old").unwrap();
    assert_eq!(
        observed.recv_timeout(Duration::from_secs(2)).unwrap(),
        b"old"
    );
    let t = Instant::now();
    let outcome = engine.deliver(crate::test_guests::event());
    assert!(matches!(outcome,lyracord_core::engine::Outcome::Continue(e) if e.text=="edited"));
    assert_eq!(
        service.storage_get(&id, "edited").unwrap().unwrap(),
        b"edited"
    );
    for i in 0..100 {
        service.storage_set(&id, "k", &[i]).unwrap();
    }
    assert_eq!(service.storage_get(&id, "k").unwrap().unwrap(), [99]);
    assert_eq!(
        service.flush(Duration::ZERO).unwrap_err().kind(),
        io::ErrorKind::TimedOut
    );
    assert!(t.elapsed() < Duration::from_millis(100));
    resume.send(()).unwrap();
    assert_eq!(observed.recv_timeout(Duration::from_secs(2)).unwrap(), [99]);
    resume.send(()).unwrap();
    service.flush(Duration::from_secs(2)).unwrap();
    drop(service);
    drop(engine);
    worker.join().unwrap();
}
