use super::Sandbox;

#[test]
fn busy_registration_retains_the_original_candidate_for_retry() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    crate::test_guests::write(&dir, "guest", ("@ENABLE@", ""));
    let sandbox = Sandbox::new().unwrap();
    let candidate = sandbox.discover(dir).unwrap().recv().unwrap().1.unwrap();
    let service =
        crate::PluginServices::open(&tmp.path().join("storage"), [&candidate.manifest().id])
            .unwrap();
    let engine = lyracord_core::engine::Engine::new(service);
    let occupied: Vec<_> = (0..4)
        .map(|_| crate::WorkerPermit::take(&sandbox.0.registrations, 4).unwrap())
        .collect();
    assert!(
        matches!(candidate.register(&engine),Err(e) if e.kind()==std::io::ErrorKind::WouldBlock)
    );
    assert!(engine.plugins().is_empty());
    drop(occupied);
    candidate
        .register(&engine)
        .unwrap()
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(engine.plugins().len(), 1);
}

#[test]
fn malformed_component_is_rejected() {
    let sandbox = Sandbox::new().unwrap();
    assert!(matches!(
        sandbox.compile(b"not wasm"),
        Err(crate::SandboxError::Component)
    ));
    assert!(matches!(
        sandbox.compile(&wat::parse_str("(module)").unwrap()),
        Err(crate::SandboxError::Component)
    ));
}

#[test]
fn empty_component_compiles() {
    let sandbox = Sandbox::new().unwrap();
    let bytes = wat::parse_str("(component)").unwrap();
    assert!(sandbox.compile(&bytes).is_ok());
}

#[test]
fn compile_representative_rust_workload() {
    let name = std::env::var_os("LYRACORD_FIXTURE_PROFILE").unwrap_or_else(|| "json".into());
    assert!(
        ["json", "unicode", "lite", "table"]
            .iter()
            .any(|n| name == *n)
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/rust-guest/workloads")
        .join(name)
        .with_extension("wasm");
    let b = std::fs::read(path).unwrap();
    let sandbox = Sandbox::new().unwrap();
    let start = std::time::Instant::now();
    std::hint::black_box(sandbox.compile(&b).unwrap());
    println!("bytes={} compile={:?}", b.len(), start.elapsed());
}

#[test]
fn maximum_size_rust_fixture_compile_profile() {
    let mut bytes = include_bytes!("../tests/rust-guest/plugin.wasm").to_vec();
    let limit = crate::COMPONENT_BYTES;
    // Unknown custom section, with a zero-length name: inert padding changes
    // file size without changing what the Rust plugin executes.
    let mut length = limit - bytes.len() - 5;
    bytes.push(0);
    while length >= 128 {
        bytes.push((length as u8 & 127) | 128);
        length >>= 7;
    }
    bytes.push(length as u8);
    bytes.resize(limit, 0);
    let sandbox = Sandbox::new().unwrap();
    let start = std::time::Instant::now();
    let component = sandbox.compile(&bytes).unwrap();
    println!(
        "accepted bytes={} compile={:?}",
        bytes.len(),
        start.elapsed()
    );
    std::hint::black_box(component);
    bytes.push(0);
    assert!(matches!(
        sandbox.compile(&bytes),
        Err(crate::SandboxError::FileLimit(crate::COMPONENT_BYTES))
    ));
}
