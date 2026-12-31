//! Kills between any two changes to the disk.

use std::collections::BTreeMap;
use std::fs;

use tar::EntryType;

use super::fixture::{DATA, Fixture, LINUX, package_with};
use super::permission::{folder_of, update};
use super::refused::package;
use super::safety::{assert_kept, files_in, selected};
use super::*;
use crate::checkpoint::run_until;
use crate::journal::JOURNAL;

#[test]
fn leftovers_of_a_killed_fetch_are_ignored_and_removed() {
    let fixture = Fixture::new();
    fixture.publish(7);
    // Stops one step later each time, until the package is partly unpacked.
    for step in 0.. {
        assert!(run_until(step, || fixture.fetch()).is_none());
        let files = files_in(&fixture.shelf());
        if files.keys().any(|path| path.ends_with(LINUX.main_binary())) {
            break;
        }
    }
    let state = fs::read_to_string(fixture.shelf().join("state.json")).unwrap();
    assert!(state.contains("incomplete"), "{state}");
    assert_eq!(fixture.names(), ["2.0.7"]);
    assert!(fixture.builds().is_empty());

    fixture.fetch().unwrap();

    assert_eq!(fixture.builds(), ["7"]);
    assert_eq!(fixture.names(), ["2.0.7"]);
}

#[test]
fn the_old_contents_resolve_until_a_republished_version_is_ready() {
    for step in 0.. {
        let fixture = Fixture::new();
        let first = package_with(LINUX, "first");
        fixture.serve(&fixture.manifest(7, &first), Reply::ok(first));
        fixture.fetch().unwrap();
        fixture.publish(7);

        let finished = run_until(step, || fixture.fetch().unwrap()).is_some();

        let builds = fixture.store.builds(LINUX).unwrap();
        assert!(!builds.is_empty(), "nothing resolves after step {step}");
        for build in builds {
            let contents = fs::read_to_string(build.main_binary()).unwrap();
            assert!(["first", "7"].contains(&&*contents), "{contents}");
        }
        if finished {
            return;
        }
    }
}

fn state_of(fixture: &Fixture) -> Value {
    let state = fs::read(fixture.shelf().join("state.json"));
    state.map_or(Value::Null, |state| serde_json::from_slice(&state).unwrap())
}

/// Puts files where a store that trusts names would delete them.
fn plant_foreign_files(fixture: &Fixture) -> BTreeMap<PathBuf, String> {
    let shelf = fixture.shelf();
    // A folder that the killed process announced but had not created yet.
    for folder in state_of(fixture)["folders"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let path = shelf.join(folder["name"].as_str().unwrap());
        if folder["status"] == "claimed" && !path.exists() {
            fs::create_dir(&path).unwrap();
            fs::write(path.join("package"), "foreign").unwrap();
            fs::write(path.join("build.json"), "foreign").unwrap();
        }
    }
    let mut folders = vec![shelf];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(&folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            }
        }
        fs::write(folder.join("note"), "foreign").unwrap();
    }
    let mut files = files_in(&fixture.shelf());
    files.retain(|_, contents| contents == "foreign");
    files
}

/// Files that neither belong to a build in the state nor are foreign.
fn litter(fixture: &Fixture, foreign: &BTreeMap<PathBuf, String>) -> Vec<PathBuf> {
    let shelf = fixture.shelf();
    let state = state_of(fixture);
    let folders = state["folders"].as_array().unwrap().iter();
    let mut known: Vec<_> = folders
        .map(|folder| shelf.join(folder["name"].as_str().unwrap()))
        .collect();
    known.extend([shelf.join("state.json"), shelf.join("lock")]);
    let mut files = files_in(&shelf);
    files.retain(|path, _| {
        !foreign.contains_key(path) && !known.iter().any(|known| path.starts_with(known))
    });
    files.into_keys().collect()
}

/// Kills the fetch of the last of `builds` after each of its steps in turn. Every time the store
/// must still offer the builds from before or the finished new one, lose no foreign file, and
/// complete the next fetch without leaving anything behind.
fn check_kills_during_the_last_of(builds: &[u32], old_builds: OldBuilds) {
    let (last, earlier) = builds.split_last().unwrap();
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.shelf().join("staging")).unwrap();
    for build in earlier {
        fixture.publish(*build);
        fixture.store.fetch(LINUX, old_builds).unwrap();
    }
    let before = selected(&fixture);
    let after = (last.to_string(), before.0.clone());
    fixture.publish(*last);
    fixture.snapshot();
    for step in 0.. {
        fixture.restore();

        let fetch = || fixture.store.fetch(LINUX, old_builds).unwrap();
        let finished = run_until(step, fetch).is_some();

        let found = selected(&fixture);
        assert!(
            [&before, &after].contains(&&found),
            "step {step}: {found:?}"
        );
        let foreign = plant_foreign_files(&fixture);

        let notices = fetch().notices;

        assert_eq!(selected(&fixture), after, "after step {step}");
        assert_kept(&foreign);
        let litter = litter(&fixture, &foreign);
        assert!(litter.is_empty(), "step {step}: {litter:?}");
        for notice in notices {
            assert!(matches!(notice, Notice::ForeignFiles(_)), "{notice}");
        }
        if finished {
            assert!(step >= 4, "only {step} steps were seen");
            return;
        }
    }
}

#[test]
fn a_kill_at_any_step_of_the_first_fetch_is_harmless() {
    check_kills_during_the_last_of(&[7], OldBuilds::Remove);
}

#[test]
fn a_kill_at_any_step_of_an_update_is_harmless() {
    check_kills_during_the_last_of(&[7, 8, 9], OldBuilds::Remove);
}

#[test]
fn a_kill_at_any_step_while_a_binary_is_kept_is_harmless() {
    check_kills_during_the_last_of(&[7, 8, 9], OldBuilds::KeepMainBinary);
}

#[test]
fn a_kill_at_any_step_of_a_rollback_is_harmless() {
    check_kills_during_the_last_of(&[8, 9, 7], OldBuilds::Remove);
    check_kills_during_the_last_of(&[7, 8, 7], OldBuilds::Remove);
}

#[test]
fn kills_at_growing_steps_on_one_store_do_not_add_up() {
    let fixture = Fixture::new();
    fixture.publish(7);
    fixture.fetch().unwrap();
    fixture.publish(8);
    for step in 0.. {
        if run_until(step, || fixture.fetch().unwrap()).is_some() {
            break;
        }
        assert!(["7", "8"].contains(&&*selected(&fixture).0));
    }
    assert_eq!(selected(&fixture), ("8".to_owned(), "7".to_owned()));
    let litter = litter(&fixture, &BTreeMap::new());
    assert!(litter.is_empty(), "{litter:?}");
    assert_eq!(fixture.names(), ["2.0.7", "2.0.8"]);
}

/// Kills fetches until `path` is announced and empty, then writes `contents` to it, as a kill in
/// the middle of a write would. Returns the file.
fn leave_half_written(fixture: &Fixture, path: &str, contents: &str) -> PathBuf {
    for step in 0.. {
        assert!(run_until(step, || fixture.fetch()).is_none(), "{path}");
        let files = files_in(&fixture.shelf());
        let found = files.iter().find(|(found, _)| found.ends_with(path));
        let Some((found, before)) = found else {
            continue;
        };
        let journal = found.ancestors().find_map(journal_in).unwrap();
        let journal = fs::read_to_string(journal).unwrap();
        let last = journal.lines().last().unwrap();
        if before.is_empty() && last.starts_with("{\"chunk\"") {
            fs::write(found, contents).unwrap();
            return found.clone();
        }
    }
    unreachable!()
}

fn journal_in(folder: &Path) -> Option<PathBuf> {
    let path = folder.join(JOURNAL);
    path.is_file().then_some(path)
}

#[test]
fn a_half_written_file_of_the_package_is_recognized_and_removed() {
    let fixture = Fixture::new();
    fixture.publish_with_data(7);
    // The whole contents are "data of 7".
    leave_half_written(&fixture, DATA, "data");

    assert_eq!(fixture.fetch().unwrap().notices, []);
    assert_eq!(fixture.names(), ["2.0.7"]);
}

#[test]
fn a_half_written_file_that_differs_from_the_package_is_kept() {
    let fixture = Fixture::new();
    fixture.publish_with_data(7);
    for contents in ["date", "data of 7 and more"] {
        let file = leave_half_written(&fixture, DATA, contents);
        assert_eq!(fixture.fetch().unwrap().notices.len(), 1);
        assert_eq!(fs::read_to_string(file).unwrap(), contents);
        fs::remove_dir_all(fixture.shelf()).unwrap();
    }
}

#[test]
fn a_half_written_package_is_kept_and_reported() {
    let fixture = Fixture::new();
    fixture.publish_with_data(7);
    let file = leave_half_written(&fixture, "package", "half");

    let notices = fixture.fetch().unwrap().notices;

    let folder = file.parent().unwrap().to_owned();
    assert_eq!(notices, [Notice::ForeignFiles(folder)]);
    assert!(file.is_file());
    assert_eq!(selected(&fixture).0, "7");
}

#[test]
fn a_half_written_copy_for_a_hard_link_is_recognized_and_removed() {
    let fixture = Fixture::new();
    let package = package(&[
        (EntryType::Regular, b"files/original", "contents"),
        (EntryType::Link, b"files/first", "files/original"),
        (EntryType::Link, b"files/second", "files/first"),
    ]);
    fixture.serve(&fixture.manifest(8, &package), Reply::ok(package));
    leave_half_written(&fixture, "files/second", "cont");

    assert_eq!(fixture.fetch().unwrap().notices, []);
    assert_eq!(fixture.names(), ["2.0.8"]);
}

#[test]
fn an_interrupted_retirement_is_resumed() {
    let fixture = Fixture::new();
    update(&fixture, &[7, 8], OldBuilds::KeepMainBinary);
    fixture.publish_with_data(9);
    fixture.snapshot();
    let fetch = || fixture.store.fetch(LINUX, OldBuilds::KeepMainBinary);
    let mut interrupted = 0;
    for step in 0.. {
        fixture.restore();
        let finished = run_until(step, || fetch().unwrap()).is_some();
        let folder = folder_of(&fixture, 7);
        let is_retiring = state_of(&fixture)["folders"]
            .as_array()
            .unwrap()
            .iter()
            .any(|folder| folder["status"] == "retiring");
        if is_retiring && !folder.join(DATA).exists() && folder.join(JOURNAL).exists() {
            interrupted += 1;
        }

        fetch().unwrap();

        let left: Vec<_> = files_in(&folder).into_keys().collect();
        let expected = [folder.join("build.json"), folder.join(LINUX.main_binary())];
        assert_eq!(left, expected, "after step {step}");
        if finished {
            break;
        }
    }
    assert!(interrupted > 0, "no step stopped in the middle");
}
