use super::*;

#[cfg(target_os = "linux")]
mod linux;

#[test]
fn only_a_running_client_that_was_never_healthy_is_stuck() {
    use std::sync::mpsc::channel;

    use lyracord_core::recovery::Stage;

    let folder = tempfile::tempdir().unwrap();
    let file = RecoveryFile::new(folder.path());
    let (end, ended) = channel();
    let is_stuck = |pid| slow::is_stuck(&file, pid, Duration::ZERO, &ended);
    assert!(is_stuck(7), "the library did not write a marker");
    for (stage, expected) in [
        (Stage::Loading, true),
        (Stage::Starting, true),
        (Stage::Healthy, false),
    ] {
        file.change(|state| {
            state.begin(7, "boot");
            state.set_stage(stage);
        })
        .unwrap();
        assert_eq!(is_stuck(7), expected, "{stage:?}");
    }
    assert!(is_stuck(8), "the marker is about another client");
    drop(end);
    assert!(
        !slow::is_stuck(&file, 8, Duration::MAX, &ended),
        "it has ended"
    );
}
