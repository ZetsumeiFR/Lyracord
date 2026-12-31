//! A missing, damaged or unreadable state file.

use std::fs;

use super::fixture::{Fixture, LINUX};
use super::safety::{assert_kept, files_in, selected};
use super::*;
use crate::checkpoint::run_until;

/// Damages the state of a store with the builds 7, 8 and 9, and kills the recovering fetch after
/// each of its steps from `first_step` on. Without `contents` the state file is removed.
fn check_recovery(contents: Option<&str>, first_step: usize) {
    let fixture = Fixture::new();
    for build in [7, 8, 9] {
        fixture.publish(build);
        let fetch = fixture.store.fetch(LINUX, OldBuilds::KeepMainBinary);
        fetch.unwrap();
    }
    let state = fixture.shelf().join("state.json");
    match contents {
        None => fs::remove_file(state).unwrap(),
        Some(contents) => fs::write(state, contents).unwrap(),
    }
    let outside = fixture.folder.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("package"), "foreign").unwrap();

    let notice = fixture.store.selection(LINUX).unwrap().notice;
    assert!(matches!(notice, Some(Notice::Recovered { found: 3, .. })));
    assert_eq!(selected(&fixture), ("9".to_owned(), "8".to_owned()));

    fixture.publish(10);
    fixture.snapshot();
    for step in first_step.. {
        fixture.restore();
        let mut before = files_in(&fixture.shelf());
        before.retain(|path, _| !path.ends_with("state.json"));
        let fetched = run_until(step, || fixture.fetch().unwrap());
        if fetched.is_none() {
            let current = selected(&fixture).0;
            assert!(["9", "10"].contains(&&*current), "step {step}: {current}");
            fixture.fetch().unwrap();
        }
        assert_eq!(selected(&fixture), ("10".to_owned(), "9".to_owned()));
        assert_eq!(files_in(&outside).len(), 1);
        let Some(fetched) = fetched else { continue };

        assert_kept(&before);
        let [
            Notice::Recovered {
                found: 3,
                set_aside,
            },
        ] = &fetched.notices[..]
        else {
            panic!("{:?}", fetched.notices);
        };
        let set_aside = set_aside.as_ref();
        let set_aside = set_aside.map(|path| fs::read_to_string(path).unwrap());
        assert_eq!(set_aside.as_deref(), contents);
        return;
    }
}

const UNINTERRUPTED: usize = 1_000_000;

#[test]
fn a_damaged_state_is_recovered_and_reported() {
    let hostile = r#"{"format":"lyracord-phoenix-state","schema_version":1,"current":null,
        "previous":null,"folders":[{"name":"../../outside","status":"incomplete"}]}"#;
    for contents in ["", "{\n  \"format\"", hostile] {
        check_recovery(Some(contents), UNINTERRUPTED);
    }
}

#[test]
fn a_recovery_is_reported_and_deletes_nothing_until_a_fetch_succeeds() {
    let fixture = Fixture::new();
    for build in [7, 8, 9] {
        fixture.publish(build);
        let fetch = fixture.store.fetch(LINUX, OldBuilds::KeepMainBinary);
        fetch.unwrap();
    }
    fs::write(fixture.shelf().join("state.json"), "foreign").unwrap();
    let before = files_in(&fixture.shelf());
    let before = before
        .into_iter()
        .filter(|(path, _)| !path.ends_with("state.json"));
    let before = before.collect();
    let is_recovery = |notice: &Notice| matches!(notice, Notice::Recovered { .. });

    fixture
        .server
        .serve("/manifest", Reply::ok("not a manifest"));
    fixture.fetch().unwrap_err();
    fixture.fetch().unwrap_err();
    assert_kept(&before);
    let notice = fixture.store.selection(LINUX).unwrap().notice;
    assert!(notice.as_ref().is_some_and(is_recovery));

    fixture.publish(10);
    assert!(fixture.fetch().unwrap().notices.iter().any(is_recovery));
    assert_kept(&before);
    assert!(fixture.store.selection(LINUX).unwrap().notice.is_none());

    fixture.fetch().unwrap();
    assert_eq!(fixture.builds(), ["10", "9"]);
}

#[test]
fn a_kill_at_any_step_of_recovering_a_missing_state_is_harmless() {
    check_recovery(None, 0);
}

#[test]
fn a_kill_at_any_step_of_recovering_a_damaged_state_is_harmless() {
    check_recovery(Some("foreign"), 0);
}

#[test]
fn a_state_that_may_not_be_read_is_an_error_and_stays() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    fixture.publish(7);
    fixture.fetch().unwrap();
    let state = fixture.shelf().join("state.json");
    fs::set_permissions(&state, fs::Permissions::from_mode(0o000)).unwrap();

    let error = fixture.fetch().unwrap_err();

    assert!(matches!(error, Error::Io { path, .. } if path == state));
    fs::set_permissions(&state, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(selected(&fixture).0, "7");
}

#[test]
fn recovery_takes_the_last_download_not_the_highest_version() {
    let fixture = Fixture::new();
    for build in [9, 8] {
        fixture.publish(build);
        fixture.fetch().unwrap();
    }
    fs::remove_file(fixture.shelf().join("state.json")).unwrap();

    assert_eq!(selected(&fixture), ("8".to_owned(), "9".to_owned()));
}
