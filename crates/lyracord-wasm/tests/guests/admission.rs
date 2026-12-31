use super::{PluginState, guests};

#[test]
fn discovery_does_not_invoke_the_compiler_or_read_a_guest_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    guests::write(tmp.path(), "candidate", ("@MANIFEST_BODY@", "unreachable"));
    std::fs::write(
        tmp.path().join("candidate/plugin.wasm"),
        b"not compiled until approved",
    )
    .unwrap();
    assert_eq!(guests::load(&guests::sandbox(), tmp.path()).len(), 1);
}

#[test]
fn discovery_reports_a_file_limit_separately_from_a_damaged_component() {
    let tmp = tempfile::tempdir().unwrap();
    guests::write(tmp.path(), "candidate", ("@ENABLE@", ""));
    std::fs::OpenOptions::new()
        .write(true)
        .open(tmp.path().join("candidate/plugin.wasm"))
        .unwrap()
        .set_len(4 * 1024 * 1024 + 1)
        .unwrap();
    let candidate = guests::sandbox()
        .discover(tmp.path().into())
        .unwrap()
        .recv()
        .unwrap()
        .1;
    assert!(matches!(
        candidate,
        Err(lyracord_wasm::SandboxError::FileLimit(4_194_304))
    ));
}

fn assert_activation_limit(addition: &str, expected: &str) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    guests::write(
        &dir,
        "guest",
        (
            "(core module $heap",
            &format!("{addition} (core module $heap"),
        ),
    );
    let (engine, _) = guests::start(tmp.path(), guests::load(&guests::sandbox(), &dir));
    let state = &engine.plugins()[0].state;
    assert!(
        matches!(state,PluginState::Faulted{reason} if reason.contains(expected)),
        "{state:?}"
    );
}

#[test]
fn approved_component_cannot_skip_preflight() {
    assert_activation_limit("(component)", "nesting");
}

#[test]
fn overlong_single_body_is_refused_even_when_total_code_fits() {
    // Inert instructions isolate encoded body length from other limits.
    let body = "nop ".repeat(16 * 1024);
    assert_activation_limit(&format!("(core module (func {body}))"), "function body");
}
