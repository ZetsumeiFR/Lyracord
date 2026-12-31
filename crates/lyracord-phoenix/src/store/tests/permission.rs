//! Files at places where the store once had permission to delete.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use super::fixture::{DATA, Fixture, LINUX};
use super::safety::{assert_kept, files_in, selected};
use super::*;
use crate::checkpoint::run_until;
use crate::journal::JOURNAL;

pub const POLICIES: [OldBuilds; 2] = [OldBuilds::Remove, OldBuilds::KeepMainBinary];

pub fn update(fixture: &Fixture, builds: &[u32], old_builds: OldBuilds) {
    for build in builds {
        fixture.publish_with_data(*build);
        fixture.store.fetch(LINUX, old_builds).unwrap();
    }
}

/// The folder of `build`, found by its version.
pub fn folder_of(fixture: &Fixture, build: u32) -> PathBuf {
    let start = format!("2.0.{build}-");
    let entries = fs::read_dir(fixture.shelf()).unwrap();
    let mut paths = entries.map(|entry| entry.unwrap().path());
    let named = |path: &PathBuf| {
        path.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with(&start)
    };
    paths.find(named).unwrap()
}

/// Writes `contents` and returns the file as something that has to survive.
fn user_file(path: PathBuf, contents: &str) -> BTreeMap<PathBuf, String> {
    fs::write(&path, contents).unwrap();
    BTreeMap::from([(path, contents.to_owned())])
}

#[test]
fn a_file_created_again_in_a_retired_build_is_kept() {
    let fixture = Fixture::new();
    update(&fixture, &[7, 8, 9], OldBuilds::KeepMainBinary);
    let folder = folder_of(&fixture, 7);
    assert!(!folder.join(DATA).exists());
    // The same contents as before, too: it is still the user's file.
    let mut mine = user_file(folder.join(DATA), "data of 7");
    mine.extend(user_file(folder.join("files/memo"), "notes"));

    fixture
        .server
        .serve("/manifest", Reply::ok("not a manifest"));
    fixture.fetch().unwrap_err();
    assert_kept(&mine);
    update(&fixture, &[9, 10, 11], OldBuilds::KeepMainBinary);
    update(&fixture, &[12, 13], OldBuilds::Remove);
    assert_kept(&mine);
}

#[test]
fn a_file_edited_in_a_build_is_kept_when_the_build_is_retired() {
    for policy in POLICIES {
        let fixture = Fixture::new();
        update(&fixture, &[7], policy);
        // As long as the original, so that only the contents tell.
        let mine = user_file(folder_of(&fixture, 7).join(DATA), "DATA OF 7");

        update(&fixture, &[8, 9, 10], policy);

        assert_kept(&mine);
    }
}

#[test]
fn whatever_replaces_a_file_of_a_build_is_kept() {
    let fixture = Fixture::new();
    let elsewhere = fixture.folder.path().join("elsewhere");
    update(&fixture, &[7], OldBuilds::Remove);
    let data = folder_of(&fixture, 7).join(DATA);
    fs::remove_file(&data).unwrap();
    symlink(&elsewhere, &data).unwrap();
    update(&fixture, &[8], OldBuilds::Remove);
    let folder = folder_of(&fixture, 8).join(DATA);
    fs::remove_file(&folder).unwrap();
    fs::create_dir(&folder).unwrap();

    update(&fixture, &[9, 10, 11], OldBuilds::Remove);

    assert_eq!(fs::read_link(data).unwrap(), elsewhere);
    assert!(folder.is_dir());
}

#[test]
fn an_old_state_file_gives_no_permission_over_newer_files() {
    let fixture = Fixture::new();
    let state = fixture.shelf().join("state.json");
    update(&fixture, &[7], OldBuilds::KeepMainBinary);
    let backup = fs::read(&state).unwrap();
    update(&fixture, &[8, 9], OldBuilds::KeepMainBinary);
    let mut mine = user_file(folder_of(&fixture, 7).join(DATA), "data of 7");
    mine.extend(files_in(&folder_of(&fixture, 8)));
    mine.extend(files_in(&folder_of(&fixture, 9)));

    fs::write(&state, backup).unwrap();
    update(&fixture, &[10, 11, 12], OldBuilds::Remove);

    assert_kept(&mine);
}

#[test]
fn an_old_state_file_does_not_cost_the_only_build() {
    let fixture = Fixture::new();
    let state = fixture.shelf().join("state.json");
    fixture.publish_with_data(7);
    for step in 0.. {
        let finished = run_until(step, || fixture.fetch().unwrap()).is_some();
        if finished {
            break;
        }
        let Ok(backup) = fs::read(&state) else {
            continue;
        };
        fixture.fetch().unwrap();
        let build = files_in(fixture.store.builds(LINUX).unwrap()[0].folder());
        fs::write(&state, backup).unwrap();
        fixture
            .server
            .serve("/manifest", Reply::ok("not a manifest"));

        fixture.fetch().unwrap_err();

        assert_kept(&build);
        fs::remove_dir_all(fixture.shelf()).unwrap();
        fixture.publish_with_data(7);
    }
}

#[test]
fn an_edited_leftover_of_a_killed_fetch_is_kept() {
    let fixture = Fixture::new();
    fixture.publish_with_data(7);
    let mut mine = BTreeMap::new();
    for step in 0.. {
        if run_until(step, || fixture.fetch().unwrap()).is_some() {
            break;
        }
        for path in files_in(&fixture.shelf()).into_keys() {
            let written = ["package", DATA, LINUX.main_binary()];
            if written.iter().any(|name| path.ends_with(name)) && !mine.contains_key(&path) {
                mine.extend(user_file(path, &format!("edited after step {step}")));
            }
        }
    }
    assert_kept(&mine);
    assert!(mine.len() > 3, "{mine:?}");
}

#[test]
fn a_leftover_that_cannot_be_removed_does_not_block_the_store() {
    let fixture = Fixture::new();
    update(&fixture, &[7, 8], OldBuilds::Remove);
    let files = folder_of(&fixture, 7).join("files");
    fs::set_permissions(&files, fs::Permissions::from_mode(0o555)).unwrap();

    update(&fixture, &[9, 10], OldBuilds::Remove);
    assert_eq!(selected(&fixture), ("10".to_owned(), "9".to_owned()));

    fs::set_permissions(&files, fs::Permissions::from_mode(0o755)).unwrap();
    update(&fixture, &[10], OldBuilds::Remove);
    assert_eq!(fixture.names(), ["2.0.10", "2.0.9"]);
}

#[test]
fn a_state_file_put_there_during_a_fetch_is_not_overwritten() {
    let fixture = Fixture::new();
    update(&fixture, &[7], OldBuilds::Remove);
    let shelf = fixture.store.shelf(LINUX);
    let (state, mut known) = shelf.load_or_recover().unwrap();
    fs::write(fixture.shelf().join("state.json"), "mine").unwrap();

    let aside = shelf.save(&state, &mut known).unwrap().unwrap();

    assert_eq!(fs::read_to_string(aside).unwrap(), "mine");
    assert_eq!(selected(&fixture).0, "7");
    assert!(shelf.save(&state, &mut known).unwrap().is_none());
}

#[test]
fn a_backup_that_is_named_like_an_unfinished_state_file_is_kept() {
    let fixture = Fixture::new();
    update(&fixture, &[7], OldBuilds::Remove);
    let state = fs::read_to_string(fixture.shelf().join("state.json")).unwrap();
    let mut mine = BTreeMap::new();
    for (name, contents) in [
        ("state.json.0123456789abcdef", &*state),
        ("state.json.0123456789abcdee", "mine"),
        ("state.json.bak", &*state),
    ] {
        mine.extend(user_file(fixture.shelf().join(name), contents));
    }

    update(&fixture, &[8, 9], OldBuilds::Remove);

    assert_kept(&mine);
}

#[test]
fn nothing_is_deleted_through_a_link_in_the_place_of_a_folder() {
    let fixture = Fixture::new();
    update(&fixture, &[7], OldBuilds::Remove);
    let files = folder_of(&fixture, 7).join("files");
    let elsewhere = fixture.folder.path().join("elsewhere");
    // The very files of the store, moved and still reachable under their old paths.
    fs::rename(&files, &elsewhere).unwrap();
    symlink(&elsewhere, &files).unwrap();
    let mine = files_in(&elsewhere);

    update(&fixture, &[8, 9, 10], OldBuilds::Remove);

    assert_kept(&mine);
    assert!(files.is_symlink());
}

#[test]
fn a_journal_that_someone_wrote_in_gives_no_permission_and_is_kept() {
    for note in ["note", "note\n", "{\"file\":{\"path\":\"x\"}} note\n"] {
        let fixture = Fixture::new();
        update(&fixture, &[7], OldBuilds::Remove);
        let folder = folder_of(&fixture, 7);
        let journal = fs::read_to_string(folder.join(JOURNAL)).unwrap();
        fs::write(folder.join(JOURNAL), journal + note).unwrap();
        let mine = files_in(&folder);

        update(&fixture, &[8, 9, 10], OldBuilds::Remove);

        assert_kept(&mine);
    }
}

#[test]
fn an_edit_that_keeps_size_and_modification_time_is_noticed() {
    let fixture = Fixture::new();
    update(&fixture, &[7], OldBuilds::Remove);
    let path = folder_of(&fixture, 7).join(DATA);
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let mine = user_file(path.clone(), "DATA OF 7");
    let file = File::options().write(true).open(&path).unwrap();
    file.set_modified(modified).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);

    update(&fixture, &[8, 9], OldBuilds::Remove);

    assert_kept(&mine);
}
