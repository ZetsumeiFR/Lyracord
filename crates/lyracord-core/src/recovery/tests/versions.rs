//! What ends the recovery: a new version, once, and the user.

use lyracord_api::SiteId;

use super::*;

#[test]
fn recovery_lasts_until_a_version_changes_or_the_user_ends_it() {
    let broken = || {
        let mut state = after([
            in_site(SiteId::Typing, Stage::Loading, SEGV),
            at(Stage::Starting, SEGV),
            at(Stage::Starting, SEGV),
        ]);
        // Whatever happens during the recovery changes nothing.
        for end in [CLEAN, SEGV, KILL] {
            state.settle(&now(), BOOT);
            state.begin(9, BOOT);
            state.set_stage(Stage::Healthy);
            state.end(9, end, BOOT);
        }
        state.settle(&now(), BOOT);
        state
    };
    let mut state = broken();
    assert_eq!(state.recovery(), Some(Reason::FailedStarts));
    assert_eq!(off(&state), [SiteId::Typing]);

    for versions in [versions("2.0.2", "0.1.0"), versions("2.0.1", "0.1.1")] {
        let mut state = broken();
        state.settle(&versions, BOOT);
        assert_eq!((state.recovery(), off(&state)), (None, vec![]));
    }
    state.reset();
    state.settle(&now(), BOOT);
    assert_eq!((state.recovery(), off(&state)), (None, vec![]));
}

#[test]
fn two_versions_in_turn_lead_to_recovery_as_fast_as_one() {
    for (stage, expected) in [
        (Stage::Loading, 2),
        (Stage::Starting, 2),
        (Stage::Healthy, 3),
    ] {
        for library in [
            now(),
            versions("2.0.1", "0.2.0"),
            versions("2.0.1", "0.0.9"),
        ] {
            let mut state = State::default();
            let mut starts = 0;
            loop {
                state.settle(&now(), BOOT);
                if state.recovery().is_some() || starts == 10 {
                    break;
                }
                starts += 1;
                state.launched();
                state.settle(&library, BOOT);
                state.begin(starts, BOOT);
                state.set_stage(stage);
                state.end(starts, SEGV, BOOT);
            }
            assert_eq!(starts, expected, "{stage:?} {library:?}");
        }
    }
}

#[test]
fn a_version_is_a_new_chance_only_once() {
    let other = versions("2.0.1", "0.2.0");
    let mut state = after([at(Stage::Starting, SEGV), at(Stage::Starting, SEGV)]);
    state.settle(&other, BOOT);
    assert_eq!(state.recovery(), None);
    for pid in [1, 2] {
        state.begin(pid, BOOT);
        state.end(pid, SEGV, BOOT);
        state.settle(&other, BOOT);
    }
    for known in [now(), other, now()] {
        // The user's own request does not make them new again.
        state.settle(&known, BOOT);
        assert_eq!(state.recovery(), Some(Reason::FailedStarts));
    }
}

#[test]
fn a_new_version_in_the_library_does_not_hide_the_launcher() {
    let mut state = after([]);
    state.launched();
    state.settle(&versions("2.0.1", "0.2.0"), BOOT);
    state.begin(1, BOOT);
    // The client has replaced its program, which the library can only tell when a launcher is there.
    state.continue_as(1, BOOT);
    assert_eq!(state.run(), None);
}
