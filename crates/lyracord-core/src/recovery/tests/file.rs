//! The file: what it keeps, and what happens when it cannot be read or written.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;

use lyracord_api::SiteId;

use super::*;

#[test]
fn the_file_keeps_everything_for_the_next_process() {
    let folder = tempfile::tempdir().unwrap();
    let data = folder.path().join("data");
    let file = RecoveryFile::new(&data);
    assert_eq!(file.load().unwrap(), State::default());
    let written = file
        .change(|state| {
            state.settle(&now(), BOOT);
            state.begin(7, BOOT);
            state.name(SiteId::Typing);
            state.name(SiteId::Ui);
            state.end(7, SEGV, BOOT);
            state.clone()
        })
        .unwrap();
    let mut read = RecoveryFile::new(&data).load().unwrap();
    assert_eq!(read, written);
    read.settle(&now(), BOOT);
    assert_eq!(off(&read), [SiteId::Typing, SiteId::Ui]);
    let mode = fs::metadata(data.join("recovery.json"))
        .unwrap()
        .permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);
}

#[test]
fn a_damaged_file_counts_as_one_failed_start() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("recovery.json");
    let file = RecoveryFile::new(folder.path());
    file.change(|state| state.begin(1, BOOT)).unwrap();
    let whole = fs::read(&path).unwrap();
    let mut damaged: Vec<Vec<u8>> = vec![vec![], b"null".into(), b"[]".into(), vec![0xff; 4096]];
    damaged.extend((1..whole.len() - 1).map(|length| whole[..length].to_vec()));
    damaged.push(
        String::from_utf8(whole.clone())
            .unwrap()
            .replace("\"loading\"", "\"later\"")
            .into(),
    );
    for bytes in damaged {
        fs::write(&path, &bytes).unwrap();
        let mut state = file.load().unwrap();
        state.settle(&now(), BOOT);
        assert_eq!(
            state.recovery(),
            None,
            "{:?}",
            String::from_utf8_lossy(&bytes)
        );
        state.begin(2, BOOT);
        state.end(2, SEGV, BOOT);
        state.settle(&now(), BOOT);
        assert_eq!(state.recovery(), Some(Reason::FailedStarts));
    }
}

#[test]
fn a_file_of_a_newer_lyracord_is_never_written_over() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("recovery.json");
    let file = RecoveryFile::new(folder.path());
    fs::write(&path, r#"{"schema_version":0,"anything":{}}"#).unwrap();
    assert_eq!(
        file.load().unwrap(),
        State::default(),
        "an older one is a new chance"
    );
    let newer = r#"{"schema_version":2,"anything":{}}"#;
    fs::write(&path, newer).unwrap();
    assert!(file.change(|_| ()).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), newer);
    file.set_aside_unreadable().unwrap();
    assert_eq!(file.load().unwrap(), State::default());
}

#[test]
fn many_versions_do_not_make_the_file_too_large() {
    let folder = tempfile::tempdir().unwrap();
    let file = RecoveryFile::new(folder.path());
    for number in 0..500 {
        let version = versions(&format!("2.0.{number} {}", "0".repeat(64)), "0.1.0");
        file.change(|state| state.settle(&version, BOOT)).unwrap();
    }
    let size = fs::metadata(folder.path().join("recovery.json"))
        .unwrap()
        .len();
    assert!(size < 8 * 1024, "{size}");
}

#[test]
fn what_is_no_file_is_an_error_and_never_waited_for() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("recovery.json");
    let status = std::process::Command::new("mkfifo")
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let file = RecoveryFile::new(folder.path());
    assert!(file.load().is_err());
    assert!(file.change(|_| ()).is_err());
}

#[test]
fn a_full_disk_leaves_the_old_file() {
    let folder = tempfile::tempdir().unwrap();
    let file = RecoveryFile::new(folder.path());
    file.change(|state| state.begin(1, BOOT)).unwrap();
    let before = file.load().unwrap();
    if !std::path::Path::new("/dev/full").exists() {
        return;
    }
    std::os::unix::fs::symlink("/dev/full", folder.path().join("recovery.json.tmp")).unwrap();
    let error = file.change(|state| state.begin(2, BOOT)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::StorageFull);
    assert_eq!(file.load().unwrap(), before);
}

#[test]
fn changes_from_many_threads_are_all_kept() {
    let folder = tempfile::tempdir().unwrap();
    RecoveryFile::new(folder.path())
        .change(|state| state.begin(1, BOOT))
        .unwrap();
    std::thread::scope(|scope| {
        for site in SiteId::ALL {
            let folder = folder.path();
            scope.spawn(move || {
                RecoveryFile::new(folder)
                    .change(|state| state.name(site))
                    .unwrap();
            });
        }
    });
    let state = RecoveryFile::new(folder.path()).load().unwrap();
    let named: BTreeSet<_> = state.run().unwrap().named().collect();
    assert_eq!(named, BTreeSet::from(SiteId::ALL));
}

#[test]
fn one_client_at_a_time_holds_the_lock() {
    let folder = tempfile::tempdir().unwrap();
    let first = ProcessLock::running(folder.path()).unwrap();
    assert!(first.is_some());
    assert!(ProcessLock::running(folder.path()).unwrap().is_none());
    drop(first);
    assert!(ProcessLock::running(folder.path()).unwrap().is_some());
}

#[test]
fn what_cannot_be_read_is_set_aside_on_request() {
    type Spoil = fn(&std::path::Path);
    let spoil: [Spoil; 3] = [
        |path| fs::write(path, vec![b' '; 70_000]).unwrap(),
        |path| {
            fs::write(path, "{}").unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
        },
        |path| fs::create_dir(path).unwrap(),
    ];
    for spoil in spoil {
        let folder = tempfile::tempdir().unwrap();
        spoil(&folder.path().join("recovery.json"));
        let file = RecoveryFile::new(folder.path());
        assert!(file.change(|_| ()).is_err());
        file.set_aside_unreadable().unwrap();
        file.change(|state| state.begin(1, BOOT)).unwrap();
        assert!(folder.path().join("recovery.damaged.json").exists());
        // What can be read stays.
        file.set_aside_unreadable().unwrap();
        assert!(file.load().unwrap().run().is_some());
    }
}

#[test]
#[cfg(target_os = "linux")]
fn the_age_of_a_client_does_not_depend_on_the_clock() {
    let folder = tempfile::tempdir().unwrap();
    let lock = ProcessLock::launch(folder.path()).unwrap().unwrap();
    assert_eq!(launched_client(folder.path()), None);
    lock.name_client(Some(7)).unwrap();
    let hours = std::time::Duration::from_secs(7200);
    for clock in [
        std::time::SystemTime::now() + hours,
        std::time::SystemTime::now() - hours,
    ] {
        let path = folder.path().join("launch.lock");
        fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(clock)
            .unwrap();
        let (pid, age) = launched_client(folder.path()).unwrap();
        assert!(pid == 7 && age < hours / 2, "{age:?}");
    }
    lock.name_client(None).unwrap();
    assert_eq!(launched_client(folder.path()), None);
}
