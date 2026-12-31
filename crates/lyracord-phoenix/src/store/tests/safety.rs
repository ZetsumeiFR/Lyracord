//! Foreign files, and the choice of the current and the previous build.

use std::collections::BTreeMap;
use std::fs;

use super::fixture::{Fixture, LINUX};
use super::*;

/// Every file below `folder` with its contents.
pub fn files_in(folder: &Path) -> BTreeMap<PathBuf, String> {
    let mut files = BTreeMap::new();
    let mut pending = vec![folder.to_owned()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let contents = fs::read(&path).unwrap();
                files.insert(path, String::from_utf8_lossy(&contents).into_owned());
            }
        }
    }
    files
}

/// Fails unless every file of `expected` is still there, unchanged.
pub fn assert_kept(expected: &BTreeMap<PathBuf, String>) {
    for (path, contents) in expected {
        let found = fs::read(path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
        assert_eq!(&String::from_utf8_lossy(&found), contents, "{path:?}");
    }
}

/// The contents of the current and of the previous main binary, or nothing.
pub fn selected(fixture: &Fixture) -> (String, String) {
    let selection = fixture.store.selection(LINUX).unwrap();
    let contents = |build: Option<Build>| {
        build.map_or(String::new(), |build| {
            assert!(build.folder().join("build.json").is_file());
            fs::read_to_string(build.main_binary()).unwrap()
        })
    };
    (contents(selection.current), contents(selection.previous))
}

#[test]
fn files_the_store_did_not_create_survive_a_fetch() {
    let fixture = Fixture::new();
    for name in [
        "readme",
        "lock",
        "staging/unrelated",
        "staging/package",
        "2.0.7/unrelated",
        "2.0.6/files/bin/discord-phoenix",
        "binaries/2.0.5/discord-phoenix",
    ] {
        let path = fixture.shelf().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "foreign").unwrap();
    }
    let foreign = files_in(&fixture.shelf());

    for build in [7, 8, 9, 10] {
        fixture.publish(build);
        fixture.fetch().unwrap();
    }

    assert_kept(&foreign);
    assert_eq!(fixture.builds(), ["10", "9"]);
}

#[test]
fn the_build_used_before_a_rollback_target_is_retired_not_the_target() {
    let fixture = Fixture::new();
    for build in [8, 9, 7, 11] {
        fixture.publish(build);
        fixture.fetch().unwrap();
    }
    assert_eq!(fixture.builds(), ["11", "7"]);
}

#[test]
fn a_rollback_to_a_stored_build_is_remembered() {
    let fixture = Fixture::new();
    for build in [7, 8, 9, 10, 9, 11] {
        fixture.publish(build);
        fixture.fetch().unwrap();
        assert_eq!(selected(&fixture).0, build.to_string());
    }
    assert_eq!(selected(&fixture), ("11".to_owned(), "9".to_owned()));
    assert_eq!(fixture.builds(), ["11", "9"]);
}

#[test]
fn something_else_named_lock_is_refused() {
    let fixture = Fixture::new();
    fixture.publish(7);
    let lock = fixture.shelf().join("lock");
    fs::create_dir_all(&lock).unwrap();

    let error = fixture.fetch().unwrap_err();

    assert!(matches!(error, Error::Occupied(path) if path == lock));
    assert!(lock.is_dir());
}

#[test]
fn a_folder_replaced_by_a_link_is_not_followed() {
    let fixture = Fixture::new();
    fixture.publish(7);
    let folder = fixture.fetch().unwrap().build.folder().to_owned();
    let elsewhere = fixture.folder.path().join("elsewhere");
    fs::rename(&folder, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &folder).unwrap();
    let foreign = files_in(&elsewhere);

    for build in [8, 9, 10] {
        fixture.publish(build);
        fixture.fetch().unwrap();
    }

    assert_kept(&foreign);
}
