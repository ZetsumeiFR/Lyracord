//! A client that starts itself again.

use super::*;

/// One `lyracord launch`: a start, and the starts that the client made itself after it.
fn launch(state: &mut State, starts: impl IntoIterator<Item = Start>) {
    state.settle(&now(), BOOT);
    state.launched();
    for (pid, start) in (1..).zip(starts) {
        state.settle(&now(), BOOT);
        state.begin(pid, BOOT);
        state.set_stage(start.stage);
        if let Some(end) = start.end {
            state.end(pid, end, BOOT);
        }
    }
    state.settle(&now(), BOOT);
}

#[test]
fn a_restart_by_the_client_does_not_excuse_the_crash_before_it() {
    // Such as the crash screen, which the user closes.
    for (crash, count, reason) in [
        (Stage::Healthy, 3, Reason::Crashes),
        (Stage::Starting, 2, Reason::FailedStarts),
    ] {
        let mut state = State::default();
        for round in 1..=count {
            assert_eq!(state.recovery(), None, "{crash:?} {round}");
            launch(&mut state, [at(crash, SEGV), at(Stage::Healthy, CLEAN)]);
        }
        assert_eq!(state.recovery(), Some(reason));
    }
    let mut state = State::default();
    for end in [SEGV, SEGV, CLEAN, SEGV] {
        launch(&mut state, [at(Stage::Healthy, end)]);
    }
    assert_eq!(
        state.recovery(),
        None,
        "a clean launch of its own still does"
    );
}

#[test]
fn a_restart_by_the_client_is_one_start_when_it_goes_well_and_counts_when_not() {
    let mut state = State::default();
    for _ in 0..5 {
        launch(
            &mut state,
            [at(Stage::Healthy, CLEAN), at(Stage::Healthy, None)],
        );
    }
    assert_eq!(state.recovery(), None);
    launch(
        &mut state,
        [at(Stage::Starting, SEGV), at(Stage::Starting, SEGV)],
    );
    assert_eq!(state.recovery(), Some(Reason::FailedStarts));
}

#[test]
fn a_client_that_replaces_itself_in_place_has_not_ended() {
    let mut state = State::default();
    state.settle(&now(), BOOT);
    state.launched();
    for _ in 0..5 {
        state.continue_as(1, BOOT);
        state.settle(&now(), BOOT);
        state.begin(1, BOOT);
    }
    assert_eq!(state.recovery(), None);
    // Another process did end, and so did one with this number in an earlier launch.
    state.continue_as(2, BOOT);
    state.settle(&now(), BOOT);
    state.launched();
    state.begin(1, BOOT);
    state.launched();
    state.continue_as(1, BOOT);
    state.settle(&now(), BOOT);
    assert_eq!(state.recovery(), Some(Reason::FailedStarts));
}
