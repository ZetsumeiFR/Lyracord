use crate::{Sandbox, SandboxError};
use std::{path::Path, time::Duration};

#[test]
fn killed_helper_faults_only_its_plugin() {
    use crate::{activation_tests::Point, test_guests};
    use lyracord_core::engine::PluginState;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("plugins");
    for id in ["first", "second"] {
        test_guests::write(&dir, id, ("@ENABLE@", ""));
    }
    let sandbox = Sandbox::new().unwrap();
    let once = AtomicBool::new(true);
    *sandbox.0.activation_probe.lock().unwrap() = Some(Arc::new(move |p, _| {
        if let Point::Helper(pid) = p
            && once.swap(false, Ordering::Relaxed)
        {
            rustix::process::kill_process(
                rustix::process::Pid::from_raw(pid as i32).unwrap(),
                rustix::process::Signal::KILL,
            )
            .unwrap();
        }
    }));
    let (engine, _) = test_guests::start(tmp.path(), test_guests::load(&sandbox, &dir));
    let infos = engine.plugins();
    assert!(
        matches!(&infos[0].state,PluginState::Faulted{reason} if reason.contains("stopped from outside"))
    );
    assert_eq!(infos[1].state, PluginState::Enabled);
}

#[test]
fn companion_repeats_preflight_before_compiling() {
    let sandbox = Sandbox::new().unwrap();
    let _slot = sandbox.0.compilers.acquire(|| {});
    // Bypass only the client's cheap filter to exercise the companion's
    // independent check. This inert component is valid Wasm outside our ABI.
    let b = wat::parse_str("(component (component))").unwrap();
    assert!(matches!(
        sandbox.0.helper.prepare(&b, |_| {}),
        Err(SandboxError::Component)
    ));
}

#[test]
fn missing_relative_and_substitute_executables_are_unavailable() {
    for path in [
        Path::new("helper"),
        Path::new("/no-such-lyracord-install/compiler"),
        Path::new("/bin/sh"),
    ] {
        assert!(matches!(
            Sandbox::open(path),
            Err(SandboxError::HelperUnavailable)
        ));
    }
}

#[test]
fn replaced_helper_path_cannot_substitute_a_new_program_after_open() {
    let tmp = tempfile::tempdir().unwrap();
    let installed = tmp
        .path()
        .canonicalize()
        .unwrap()
        .join("lyracord-wasm-compiler");
    std::fs::copy(env!("LYRACORD_BUILT_HELPER"), &installed).unwrap();
    let sandbox = Sandbox::open(&installed).unwrap();
    std::fs::remove_file(&installed).unwrap();
    std::fs::copy("/bin/sh", &installed).unwrap();
    let component = wat::parse_str("(component)").unwrap();
    assert!(sandbox.compile(&component).is_ok());
    assert!(matches!(
        Sandbox::open(&installed),
        Err(SandboxError::HelperUnavailable)
    ));
}

#[test]
fn independent_client_handles_share_the_two_helper_slots() {
    let exe = Path::new(env!("LYRACORD_BUILT_HELPER"));
    let a = Sandbox::open(exe).unwrap();
    let b = Sandbox::open(exe).unwrap();
    assert!(std::sync::Arc::ptr_eq(&a.0.compilers, &b.0.compilers));
}

#[test]
fn stand_in_failures_are_bounded_and_classified_without_deserializing() {
    use crate::helper_process::test_exchange;
    for (script, expected) in [
        ("exec /bin/cat >/dev/null", "outside"),
        ("kill -KILL $$", "outside"),
        ("kill -ABRT $$", "outside"),
        ("exit 66", "budget"),
        ("exit 0", "protocol"),
        ("printf 'other-build\\n'", "protocol"),
        ("printf '%s\\n\\377\\377\\377\\377' \"$1\"", "protocol"),
        ("printf '%s\\n\\000\\000\\000\\004junk' \"$1\"", "protocol"),
        ("printf '%s\\n\\000\\000\\000\\001xy' \"$1\"", "protocol"),
        ("printf '%s\\n\\000\\000\\000\\004xy' \"$1\"", "protocol"),
        ("exit 65", "damaged"),
    ] {
        let err = test_exchange(script, Duration::from_secs(1)).unwrap_err();
        assert!(
            match expected {
                "budget" => matches!(err, SandboxError::PreparationLimit),
                "outside" => matches!(err, SandboxError::PreparationInterrupted),
                "protocol" => matches!(err, SandboxError::HelperProtocol),
                "damaged" => matches!(err, SandboxError::Component),
                _ => unreachable!(),
            },
            "{expected}: {err}"
        );
    }
}

/// Every other part of these replies is right, so only the named check can refuse them.
#[test]
fn a_reply_of_another_build_or_a_short_one_never_leaves_the_exchange() {
    use crate::helper_process::stand_in;
    let wall = Duration::from_secs(30);
    let whole = "printf '%s\\n\\000\\000\\000\\004good' \"$1\"";
    assert_eq!(stand_in(whole, wall).unwrap(), b"good");
    for script in [
        "printf '%s!\\n\\000\\000\\000\\004good' \"${1%?}\"",
        "printf '%s\\n\\000\\000\\000\\004goo' \"$1\"",
        "printf '%s\\n\\000\\000' \"$1\"",
    ] {
        assert!(
            matches!(stand_in(script, wall), Err(SandboxError::HelperProtocol)),
            "{script}"
        );
    }
}

/// With one limit, Linux ends an overrun by the same signal as a kill from outside.
#[test]
fn the_processor_limit_has_a_signal_of_its_own() {
    use crate::helper_process::stand_in;
    let wall = Duration::from_secs(60);
    let limits =
        r#"test "$(ulimit -St)" -lt "$(ulimit -Ht)" && printf '%s\n\000\000\000\004good' "$1""#;
    assert_eq!(stand_in(limits, wall).unwrap(), b"good");
    // One second instead of ten; the kernel does the rest.
    let burn = "ulimit -St 1; while :; do :; done";
    assert!(matches!(
        stand_in(burn, wall),
        Err(SandboxError::PreparationLimit)
    ));
}

/// An ignored signal stays ignored in a child process, unless somebody resets it.
#[test]
fn a_client_that_ignores_the_processor_signal_still_recognises_an_overrun() {
    use crate::helper_process::stand_in;
    const KEY: &str = "LYRACORD_TEST_IGNORES_XCPU";
    const NAME: &str =
        "helper_tests::a_client_that_ignores_the_processor_signal_still_recognises_an_overrun";
    if std::env::var_os(KEY).is_some() {
        let burn = "ulimit -St 1; ulimit -Ht 2; while :; do :; done";
        let result = stand_in(burn, Duration::from_secs(60));
        assert!(
            matches!(result, Err(SandboxError::PreparationLimit)),
            "{result:?}"
        );
        return;
    }
    let client = std::process::Command::new("/bin/sh")
        .args(["-c", "trap '' XCPU; exec \"$@\"", "sh"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", NAME])
        .env(KEY, "1")
        .output()
        .unwrap();
    assert!(
        client.status.success(),
        "{}",
        String::from_utf8_lossy(&client.stdout)
    );
}
