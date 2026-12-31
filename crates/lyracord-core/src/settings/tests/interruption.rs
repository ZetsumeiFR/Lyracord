//! A save stopped at each step, as a crash or a full disk would.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::super::files::{DiskFiles, Files};
use super::*;

/// Performs a number of steps on the real disk, then fails every later one. A stopped write
/// leaves half of its content behind.
struct StopsAfter(AtomicUsize);

impl StopsAfter {
    fn step(&self) -> io::Result<()> {
        self.0
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .map(drop)
            .map_err(|_| io::Error::other("stopped"))
    }
}

impl Files for StopsAfter {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        DiskFiles.read(path)
    }

    fn write(&self, path: &Path, content: &[u8]) -> io::Result<()> {
        if let Err(stopped) = self.step() {
            DiskFiles.write(path, &content[..content.len() / 2])?;
            return Err(stopped);
        }
        DiskFiles.write(path, content)
    }

    fn flush(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        DiskFiles.flush(path)
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.step()?;
        DiskFiles.rename(from, to)
    }

    fn flush_folder(&self, path: &Path) -> io::Result<()> {
        self.step()?;
        DiskFiles.flush_folder(path)
    }
}

/// Saves speed 9 with a stop after each step in turn. `old` is the speed found before the
/// save, `commit` the number of steps after which the new one must be found.
fn stop_everywhere(prepare: impl Fn() -> (TempDir, SettingsStore), old: i64, commit: usize) {
    for steps in 0..=commit + 1 {
        let (folder, store) = prepare();
        let before = store.load().expect("the state before");
        assert_eq!(speed_of(&before.settings), old);

        let mut stopping = SettingsStore::new(folder.path());
        stopping.files = Box::new(StopsAfter(AtomicUsize::new(steps)));
        let result = set_speed(&stopping, 9);

        let after = store.load().expect("a loadable state");
        if steps < commit {
            assert!(
                matches!(result, Err(SettingsError::Io { .. })),
                "{steps}: {result:?}"
            );
            assert_eq!(after, before, "stopped after {steps} steps");
        } else {
            match (steps - commit, &result) {
                (0, Err(SettingsError::NotDurable { .. })) | (1, Ok(_)) => {}
                (_, other) => panic!("{steps}: {other:?}"),
            }
            assert_eq!(
                (speed_of(&after.settings), after.recovery),
                (9, None),
                "{steps}"
            );
        }

        set_speed(&store, 10).expect("leftovers do not block the next save");
        assert_eq!(speed_of(&store.load().expect("a reload").settings), 10);
    }
}

#[test]
fn a_stopped_save_leaves_the_old_or_the_new_settings() {
    // Copy to the backup (write, flush, rename), then the same three for the main file.
    stop_everywhere(two_saves, 2, 6);
}

#[test]
fn a_stopped_first_save_leaves_defaults_or_the_new_settings() {
    let empty = || {
        let folder = TempDir::new().expect("a temporary folder");
        let store = SettingsStore::new(folder.path());
        (folder, store)
    };
    stop_everywhere(empty, 3, 3);
}

#[test]
fn a_stopped_save_over_a_damaged_file_keeps_the_backup() {
    let damaged = || {
        let (folder, store) = two_saves();
        put(folder.path(), "settings.json", "broken");
        (folder, store)
    };
    stop_everywhere(damaged, 1, 6);
}

#[test]
fn a_stopped_save_after_damage_brings_no_permission_back() {
    for steps in 0..=7 {
        let (folder, store) = super::damage::revoked_after_a_grant();
        put(folder.path(), "settings.json", "broken");
        let mut stopping = SettingsStore::new(folder.path());
        stopping.files = Box::new(StopsAfter(AtomicUsize::new(steps)));
        let result = stopping.update(|settings| {
            settings.set_active_theme(Some("dusk".to_owned()));
            Ok(())
        });
        assert_eq!(result.is_ok(), steps == 7, "{steps}: {result:?}");
        let after = store.load().expect("a loadable state").settings;
        assert_eq!(after.granted(&plugin()), [].into(), "{steps}");
        assert!(after.is_wanted(&plugin()), "{steps}");
    }
}

#[test]
fn a_stopped_revocation_never_reports_success() {
    let granted = [Permission::MessageSend].into();
    for steps in 0..=7 {
        let folder = TempDir::new().expect("a temporary folder");
        let store = SettingsStore::new(folder.path());
        store
            .update(|settings| {
                settings.grant(&plugin(), &granted);
                Ok(())
            })
            .expect("the grant");
        let mut stopping = SettingsStore::new(folder.path());
        stopping.files = Box::new(StopsAfter(AtomicUsize::new(steps)));
        let result = stopping.update(|settings| {
            settings.revoke_permissions(&plugin());
            Ok(())
        });
        let after = store.load().expect("a loadable state").settings;
        let revoked = after.granted(&plugin()).is_empty();
        match (steps, result) {
            (0..6, Err(SettingsError::Io { .. })) => assert!(!revoked, "{steps}"),
            (6, Err(SettingsError::NotDurable { .. })) | (7, Ok(_)) => assert!(revoked, "{steps}"),
            (_, other) => panic!("{steps}: {other:?}"),
        }
    }
}
