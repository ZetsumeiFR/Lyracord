mod file;
mod restart;
mod versions;

use lyracord_api::SiteId;

use super::*;

const BOOT: &str = "this boot";
const SEGV: End = End::Signal(11);
const ABORT: End = End::Signal(6);
const KILL: End = End::Signal(9);
const CLEAN: End = End::Exit(0);

fn versions(phoenix: &str, lyracord: &str) -> Versions {
    Versions {
        phoenix: phoenix.to_owned(),
        lyracord: lyracord.to_owned(),
    }
}

fn now() -> Versions {
    versions("2.0.1", "0.1.0")
}

/// One start as the loader and the launcher write it down.
struct Start {
    stage: Stage,
    named: Option<SiteId>,
    end: Option<End>,
}

fn at(stage: Stage, end: impl Into<Option<End>>) -> Start {
    Start {
        stage,
        named: None,
        end: end.into(),
    }
}

fn in_site(site: SiteId, stage: Stage, end: impl Into<Option<End>>) -> Start {
    Start {
        named: Some(site),
        ..at(stage, end)
    }
}

/// The state that the start after all of these finds.
fn after(starts: impl IntoIterator<Item = Start>) -> State {
    let mut state = State::default();
    for (pid, start) in (1..).zip(starts) {
        state.settle(&now(), BOOT);
        state.begin(pid, BOOT);
        state.set_stage(start.stage);
        if let Some(site) = start.named {
            state.name(site);
        }
        if let Some(end) = start.end {
            state.end(pid, end, BOOT);
        }
    }
    state.settle(&now(), BOOT);
    state
}

fn off(state: &State) -> Vec<SiteId> {
    SiteId::ALL
        .into_iter()
        .filter(|site| state.is_off(*site))
        .collect()
}

#[test]
fn a_named_site_is_the_only_thing_that_is_off() {
    for end in [
        Some(SEGV),
        Some(ABORT),
        Some(End::Exit(101)),
        Some(KILL),
        None,
    ] {
        for stage in [Stage::Loading, Stage::Starting, Stage::Healthy] {
            let state = after([in_site(SiteId::Typing, stage, end)]);
            assert_eq!(off(&state), [SiteId::Typing], "{stage:?} {end:?}");
            assert_eq!(state.recovery(), None);
        }
    }
    let state = after([in_site(SiteId::Typing, Stage::Loading, CLEAN)]);
    assert!(
        off(&state).is_empty(),
        "a clean end during a long first call"
    );
}

#[test]
fn a_site_that_was_done_is_not_blamed() {
    let mut state = State::default();
    state.settle(&now(), BOOT);
    state.begin(1, BOOT);
    state.name(SiteId::Typing);
    state.name(SiteId::Ui);
    state.unname(SiteId::Typing);
    state.end(1, SEGV, BOOT);
    state.settle(&now(), BOOT);
    assert_eq!(off(&state), [SiteId::Ui]);
}

#[test]
fn sites_that_fail_one_after_the_other_are_all_off_without_recovery() {
    let state = after(SiteId::ALL.map(|site| in_site(site, Stage::Loading, ABORT)));
    assert_eq!(off(&state), SiteId::ALL);
    assert_eq!(state.recovery(), None);
}

#[test]
fn the_second_failed_start_in_a_row_starts_the_recovery() {
    for stage in [Stage::Loading, Stage::Starting] {
        for end in [SEGV, ABORT, End::Exit(1)] {
            assert_eq!(after([at(stage, end)]).recovery(), None);
            let state = after([at(stage, end), at(stage, end)]);
            assert_eq!(state.recovery(), Some(Reason::FailedStarts));
            assert!(off(&state).is_empty());
        }
    }
    for between in [
        at(Stage::Starting, CLEAN),
        at(Stage::Healthy, SEGV),
        at(Stage::Healthy, KILL),
        in_site(SiteId::Ui, Stage::Loading, SEGV),
    ] {
        let state = after([
            at(Stage::Starting, SEGV),
            between,
            at(Stage::Starting, SEGV),
        ]);
        assert_eq!(state.recovery(), None, "not in a row");
    }
}

#[test]
fn the_third_crash_in_a_row_starts_the_recovery() {
    let crash = || at(Stage::Healthy, SEGV);
    assert_eq!(after([crash(), crash()]).recovery(), None);
    let state = after([crash(), crash(), crash()]);
    assert_eq!(state.recovery(), Some(Reason::Crashes));
    let state = after([crash(), crash(), at(Stage::Healthy, CLEAN), crash()]);
    assert_eq!(state.recovery(), None, "not in a row");
    let state = after([crash(), crash(), at(Stage::Healthy, KILL), crash()]);
    assert_eq!(
        state.recovery(),
        Some(Reason::Crashes),
        "a kill proves nothing"
    );
}

/// Every way to end that is the user's own act, or that nobody saw.
fn kills() -> Vec<Option<End>> {
    let signals = [1, 2, 3, 9, 15].map(End::Signal);
    // What a shell or the client itself makes of the same signals.
    let codes = [129, 130, 131, 137, 143].map(End::Exit);
    signals
        .into_iter()
        .chain(codes)
        .map(Some)
        .chain([None])
        .collect()
}

#[test]
fn whoever_kills_a_start_had_a_reason() {
    for end in kills() {
        for stage in [Stage::Loading, Stage::Starting] {
            assert_eq!(after([at(stage, end)]).recovery(), None);
            let state = after([at(stage, end), at(stage, end)]);
            assert_eq!(
                state.recovery(),
                Some(Reason::FailedStarts),
                "{stage:?} {end:?}"
            );
        }
    }
}

#[test]
fn a_kill_of_a_healthy_client_is_no_crash_of_ours() {
    for end in kills() {
        let state = after((0..5).map(|_| at(Stage::Healthy, end)));
        assert_eq!(state.recovery(), None, "{end:?}");
    }
}

#[test]
fn a_stage_never_goes_back() {
    let mut state = State::default();
    state.begin(1, BOOT);
    state.set_stage(Stage::Healthy);
    state.set_stage(Stage::Starting);
    assert_eq!(state.run().unwrap().stage(), Stage::Healthy);
}

#[test]
fn a_restart_of_the_computer_is_nobodys_fault() {
    let mut state = State::default();
    for _ in 0..5 {
        state.settle(&now(), "next boot");
        state.begin(1, BOOT);
        state.name(SiteId::Typing);
    }
    state.settle(&now(), "next boot");
    assert_eq!((state.recovery(), off(&state)), (None, vec![]));
}

#[test]
fn the_user_can_ask_for_the_recovery() {
    let mut state = after([]);
    state.ask_for_recovery();
    state.settle(&now(), BOOT);
    assert_eq!(state.recovery(), Some(Reason::Asked));
}

#[test]
fn a_crash_before_the_marker_counts_as_a_failed_start() {
    let mut state = State::default();
    for pid in [1, 2] {
        state.settle(&now(), BOOT);
        assert_eq!(state.recovery(), None);
        state.end(pid, SEGV, BOOT);
    }
    state.settle(&now(), BOOT);
    assert_eq!(state.recovery(), Some(Reason::FailedStarts));
}

#[test]
fn the_launcher_corrects_a_clean_end_only_with_a_bad_one() {
    let mut state = after([]);
    state.begin(1, BOOT);
    state.set_stage(Stage::Starting);
    state.end(1, CLEAN, BOOT);
    state.end(1, End::Exit(1), BOOT);
    state.settle(&now(), BOOT);
    state.begin(2, BOOT);
    state.end(2, End::Exit(1), BOOT);
    state.end(2, CLEAN, BOOT);
    state.settle(&now(), BOOT);
    assert_eq!(state.recovery(), Some(Reason::FailedStarts));
}
