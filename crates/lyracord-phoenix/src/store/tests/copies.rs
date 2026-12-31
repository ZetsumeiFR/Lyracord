//! Copied, renamed and restored builds and stores.

use std::fs;

use super::fixture::{DATA, Fixture, copy_folder};
use super::permission::{POLICIES, folder_of, update};
use super::safety::{assert_kept, files_in, selected};
use super::*;

#[test]
fn a_copy_of_a_build_is_kept_when_the_state_is_recovered() {
    for edited in [true, false] {
        for damage in [None, Some("{")] {
            for policy in POLICIES {
                let fixture = Fixture::new();
                update(&fixture, &[7], policy);
                let copy = fixture.shelf().join("my-backup");
                copy_folder(&folder_of(&fixture, 7), &copy);
                if edited {
                    fs::write(copy.join(DATA), "my own working copy").unwrap();
                }
                let mine = files_in(&copy);
                let state = fixture.shelf().join("state.json");
                match damage {
                    None => fs::remove_file(state).unwrap(),
                    Some(contents) => fs::write(state, contents).unwrap(),
                }

                update(&fixture, &[7, 7, 8, 9, 10, 11], policy);

                assert_kept(&mine);
                assert_eq!(selected(&fixture), ("11".to_owned(), "10".to_owned()));
            }
        }
    }
}

#[test]
fn a_renamed_build_folder_is_kept_with_and_without_a_state() {
    for lose_state in [true, false] {
        let fixture = Fixture::new();
        update(&fixture, &[7, 8], OldBuilds::Remove);
        let renamed = fixture.shelf().join("keep-this");
        fs::rename(folder_of(&fixture, 7), &renamed).unwrap();
        let mine = files_in(&renamed);
        if lose_state {
            fs::remove_file(fixture.shelf().join("state.json")).unwrap();
        }

        update(&fixture, &[8, 9, 10, 11], OldBuilds::Remove);

        assert_kept(&mine);
    }
}

#[test]
fn a_build_folder_replaced_by_its_copy_is_kept() {
    let fixture = Fixture::new();
    update(&fixture, &[7], OldBuilds::Remove);
    let folder = folder_of(&fixture, 7);
    let original = fixture.folder.path().join("original");
    fs::rename(&folder, &original).unwrap();
    copy_folder(&original, &folder);
    let mine = files_in(&folder);

    update(&fixture, &[8, 9, 10], OldBuilds::Remove);

    assert_kept(&mine);
}

#[test]
fn nothing_is_deleted_from_a_copy_of_the_whole_store() {
    let fixture = Fixture::new();
    update(&fixture, &[7, 8], OldBuilds::Remove);
    fixture.snapshot();
    // From now on the store is the copy, with the state of the original.
    fixture.restore_as_copy();
    let mut mine = files_in(&fixture.shelf());
    mine.retain(|path, _| !path.ends_with("state.json"));
    assert_eq!(selected(&fixture), ("8".to_owned(), "7".to_owned()));

    update(&fixture, &[9, 10, 11], OldBuilds::Remove);

    assert_kept(&mine);
    assert_eq!(selected(&fixture), ("11".to_owned(), "10".to_owned()));
}

#[test]
fn a_copy_and_leftovers_are_reported() {
    let fixture = Fixture::new();
    update(&fixture, &[7], OldBuilds::Remove);
    let folder = folder_of(&fixture, 7);
    let copy = fixture.shelf().join("my-backup");
    copy_folder(&folder, &copy);
    fs::remove_file(fixture.shelf().join("state.json")).unwrap();
    fs::write(folder.join(DATA), "DATA OF 7").unwrap();

    let notices = |build| {
        fixture.publish_with_data(build);
        fixture.fetch().unwrap().notices
    };
    assert!(notices(7).contains(&Notice::Unproven(copy)));
    assert_eq!(notices(8), []);
    assert_eq!(notices(9), [Notice::ForeignFiles(folder)]);
    assert_eq!(notices(10), []);
}

#[test]
fn a_copy_is_used_and_reported_when_nothing_better_is_left() {
    let fixture = Fixture::new();
    update(&fixture, &[7], OldBuilds::Remove);
    fixture.snapshot();
    fixture.restore_as_copy();
    fs::remove_file(fixture.shelf().join("state.json")).unwrap();
    assert_eq!(selected(&fixture).0, "7");
    let mine = files_in(&folder_of(&fixture, 7));

    fixture.publish_with_data(7);
    let fetched = fixture.fetch().unwrap();

    assert!(!fetched.downloaded);
    let copy = folder_of(&fixture, 7);
    assert!(fetched.notices.contains(&Notice::Unproven(copy)));
    update(&fixture, &[8, 9, 10], OldBuilds::Remove);
    assert_kept(&mine);
}
