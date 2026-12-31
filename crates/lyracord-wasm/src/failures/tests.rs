use super::FailureMemory;
use crate::{Sandbox, activation_tests::Point, test_guests};
use lyracord_core::engine::PluginState;
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

/// One client start: how often the helper ran, and where the only plugin ended.
fn start(folder: &Path, dir: &Path, kill: bool) -> (usize, PluginState) {
    let sandbox = Sandbox::open_with(
        Path::new(env!("LYRACORD_BUILT_HELPER")),
        Default::default(),
        Some(FailureMemory::new(folder)),
    )
    .unwrap();
    let runs = Arc::new(AtomicUsize::new(0));
    let seen = runs.clone();
    *sandbox.0.activation_probe.lock().unwrap() = Some(Arc::new(move |point, _| {
        if let Point::Helper(pid) = point {
            seen.fetch_add(1, Ordering::Relaxed);
            if kill {
                let pid = rustix::process::Pid::from_raw(pid as i32).unwrap();
                rustix::process::kill_process(pid, rustix::process::Signal::KILL).unwrap();
            }
        }
    }));
    let run = tempfile::tempdir().unwrap();
    let (engine, _) = test_guests::start(run.path(), test_guests::load(&sandbox, dir));
    let state = engine.plugins()[0].state.clone();
    (runs.load(Ordering::Relaxed), state)
}

fn is_remembered(state: &PluginState) -> bool {
    matches!(state, PluginState::Faulted { reason } if reason.contains("failed before"))
}

/// Passes the preflight, which does not check types, and is refused by the real compiler.
const INVALID: (&str, &str) = ("@ENABLE@", "i64.const 1 i32.const 1 i32.add drop");

#[test]
fn a_failed_file_is_tried_again_only_after_a_change_or_on_request() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, folder) = (tmp.path().join("plugins"), tmp.path().join("failures"));
    test_guests::write(&dir, "guest", INVALID);
    let (runs, state) = start(&folder, &dir, false);
    assert!(matches!(state, PluginState::Faulted { .. }) && !is_remembered(&state));
    assert_eq!(runs, 1);
    for _ in 0..2 {
        let (runs, state) = start(&folder, &dir, false);
        assert_eq!(runs, 0);
        assert!(is_remembered(&state), "{state:?}");
    }

    let sandbox = Sandbox::new().unwrap();
    let hash = test_guests::load(&sandbox, &dir)[0].sha256();
    FailureMemory::new(&folder).forget(&hash).unwrap();
    assert_eq!(start(&folder, &dir, false).0, 1);
    test_guests::write(&dir, "guest", ("@ENABLE@", "nop"));
    assert_eq!(start(&folder, &dir, false), (1, PluginState::Enabled));
}

#[test]
fn a_component_with_a_wrong_interface_is_compiled_only_once() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, folder) = (tmp.path().join("plugins"), tmp.path().join("failures"));
    let renamed = (
        r#"(func (export "typing") (param "channel" u64)"#,
        r#"(func (export "typings") (param "channel" u64)"#,
    );
    test_guests::write(&dir, "guest", renamed);
    let (runs, state) = start(&folder, &dir, false);
    assert!(
        matches!(&state, PluginState::Faulted { reason } if reason.contains("incompatible interface"))
    );
    assert!(runs == 1 && !is_remembered(&state), "{state:?}");
    let (runs, state) = start(&folder, &dir, false);
    assert!(runs == 0 && is_remembered(&state), "{state:?}");
}

#[test]
fn a_helper_killed_from_outside_is_tried_again_at_the_next_start() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, folder) = (tmp.path().join("plugins"), tmp.path().join("failures"));
    test_guests::write(&dir, "guest", ("@ENABLE@", ""));
    let (runs, state) = start(&folder, &dir, true);
    assert_eq!(runs, 1);
    assert!(matches!(state, PluginState::Faulted { .. }), "{state:?}");
    assert_eq!(start(&folder, &dir, false), (1, PluginState::Enabled));
}

#[test]
fn a_record_of_another_compiler_build_or_a_damaged_one_is_ignored() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, folder) = (tmp.path().join("plugins"), tmp.path().join("failures"));
    test_guests::write(&dir, "guest", INVALID);
    start(&folder, &dir, false);
    let record = std::fs::read_dir(&folder).unwrap().next().unwrap().unwrap();
    let text = std::fs::read_to_string(record.path()).unwrap();
    for other in [text.replacen("LYRACORD", "OTHER", 1), text[..20].into()] {
        std::fs::write(record.path(), other).unwrap();
        let (runs, state) = start(&folder, &dir, false);
        assert!(runs == 1 && !is_remembered(&state), "{state:?}");
    }
}

#[test]
fn only_a_certain_fault_of_the_file_is_remembered() {
    use crate::SandboxError as E;
    for (error, expected) in [
        (E::Component, true),
        (E::Interface, true),
        (E::Structure("functions (2048)"), true),
        (E::PreparationLimit, true),
        (E::PreparationInterrupted, false),
        (E::CompilerUnavailable, false),
        (E::HelperUnavailable, false),
        (E::HelperProtocol, false),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let memory = FailureMemory::new(folder.path());
        memory.remember(&[1; 32], &error);
        match memory.recall(&[1; 32]) {
            Ok(()) => assert!(!expected, "{error}"),
            Err(E::FailedBefore(reason)) => assert!(expected && reason == error.to_string()),
            Err(other) => panic!("{other}"),
        }
    }
}

#[test]
fn old_records_make_room_for_new_ones() {
    let folder = tempfile::tempdir().unwrap();
    let memory = FailureMemory::new(folder.path());
    for n in 0..70 {
        memory.remember(&[n; 32], &crate::SandboxError::Component);
        assert!(memory.recall(&[n; 32]).is_err());
    }
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 64);
}

#[test]
fn a_missing_helper_and_a_success_leave_no_record() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, folder) = (tmp.path().join("plugins"), tmp.path().join("failures"));
    test_guests::write(&dir, "guest", ("@ENABLE@", ""));
    assert_eq!(start(&folder, &dir, false), (1, PluginState::Enabled));
    FailureMemory::new(&folder).remember(&[0; 32], &crate::SandboxError::HelperUnavailable);
    assert!(!folder.exists());
}
