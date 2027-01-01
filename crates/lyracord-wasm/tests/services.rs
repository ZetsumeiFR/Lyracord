use std::time::Duration;

use lyracord_api::{LogLevel, PluginId};
use lyracord_core::engine::Services;
use lyracord_wasm::PluginServices;

#[test]
fn key_count_limit_is_independent_of_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let id = "guest".parse().unwrap();
    let svc = PluginServices::open(dir.path(), [&id]).unwrap();
    for i in 0..1024 {
        svc.storage_set(&id, &i.to_string(), &[]).unwrap();
    }
    assert!(svc.storage_set(&id, "more", &[]).is_err());
    svc.storage_set(&id, "0", b"changed").unwrap();
    svc.storage_remove(&id, "0").unwrap();
    svc.storage_set(&id, "more", &[]).unwrap();
    svc.flush(Duration::from_secs(2)).unwrap();
}

#[test]
fn corrupt_account_and_deferred_save_error_are_reported_separately_from_guest_writes() {
    let dir = tempfile::tempdir().unwrap();
    let good: PluginId = "good".parse().unwrap();
    let broken: PluginId = "broken".parse().unwrap();
    std::fs::write(dir.path().join("broken"), b"bad json").unwrap();
    let svc = PluginServices::open(dir.path(), [&good, &broken]).unwrap();
    assert!(svc.failed_saves().contains(&broken));
    assert!(svc.storage_get(&broken, "k").is_err());
    std::fs::create_dir(dir.path().join("good")).unwrap();
    svc.storage_set(&good, "k", b"fixture").unwrap();
    assert_eq!(svc.storage_get(&good, "k").unwrap().unwrap(), b"fixture");
    assert!(svc.flush(Duration::from_secs(2)).is_err());
    assert!(svc.failed_saves().contains(&good));
    std::fs::remove_dir(dir.path().join("good")).unwrap();
    // The unreadable 'broken' account remains reported; 'good' retries without a guest write.
    assert!(svc.flush(Duration::from_secs(2)).is_err());
    assert!(!svc.failed_saves().contains(&good));
    assert!(dir.path().join("good").is_file());
}

#[test]
fn full_log_queue_drops_without_blocking() {
    let dir = tempfile::tempdir().unwrap();
    let ids: Vec<PluginId> = (0..7)
        .map(|i| format!("log-{i}").parse().unwrap())
        .collect();
    let services = PluginServices::open(dir.path(), &ids).unwrap();
    for id in ids {
        for _ in 0..10 {
            services.log(&id, LogLevel::Info, "fixture");
        }
    }
    assert_eq!(services.take_logs().len(), 64);
    assert_eq!(services.dropped_logs(), 6);
}

#[test]
fn storage_is_isolated_quota_bound_and_survives_restart() {
    let dir = tempfile::tempdir().unwrap();
    let first: PluginId = "first".parse().unwrap();
    let other: PluginId = "other".parse().unwrap();
    let open = || PluginServices::open(dir.path(), [&first, &other]).unwrap();
    let service = open();
    service.storage_set(&first, "key", b"value").unwrap();
    assert_eq!(service.storage_get(&other, "key").unwrap(), None);
    assert!(
        service
            .storage_set(&first, "key", &vec![0; 1024 * 1024 - 2])
            .is_err()
    );
    service.flush(Duration::from_secs(2)).unwrap();
    drop(service);
    assert_eq!(
        open().storage_get(&first, "key").unwrap().unwrap(),
        b"value"
    );
}

#[test]
fn logs_have_one_bounded_line_and_a_sliding_rate_limit() {
    let dir = tempfile::tempdir().unwrap();
    let id: PluginId = "first".parse().unwrap();
    let service = PluginServices::open(dir.path(), [&id]).unwrap();
    for _ in 0..11 {
        service.log(&id, LogLevel::Info, &"é\n".repeat(150));
    }
    let lines = service.take_logs();
    assert_eq!(lines.len(), 10);
    assert_eq!(service.dropped_logs(), 1);
    for line in lines {
        assert_eq!(line.text.chars().count(), 200);
        assert!(!line.text.contains('\n'));
    }
}

#[test]
fn what_cut_off_saves_left_behind_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let id: PluginId = "first".parse().unwrap();
    let service = PluginServices::open(dir.path(), [&id]).unwrap();
    service.storage_set(&id, "key", b"value").unwrap();
    service.flush(Duration::from_secs(2)).unwrap();
    drop(service);
    // As the killed process leaves it, under a name that the library for temporary files gives.
    let (_, cut_off) = tempfile::NamedTempFile::new_in(dir.path())
        .unwrap()
        .keep()
        .unwrap();
    std::fs::write(&cut_off, b"{\"key\":[1").unwrap();
    std::fs::write(dir.path().join("unknown"), b"{}").unwrap();
    // What cannot be removed does not keep the rest, whatever comes first in the folder.
    let more: Vec<_> = (0..20)
        .map(|number| dir.path().join(format!(".tmp-file-{number}")))
        .collect();
    for (number, file) in more.iter().enumerate() {
        std::fs::write(file, b"{").unwrap();
        std::fs::create_dir(dir.path().join(format!(".tmp-folder-{number}"))).unwrap();
    }
    let service = PluginServices::open(dir.path(), [&id]).unwrap();
    assert!(!cut_off.exists());
    assert!(more.iter().all(|file| !file.exists()));
    assert!(
        dir.path().join("unknown").exists(),
        "of a plugin that is gone for now"
    );
    assert_eq!(service.storage_get(&id, "key").unwrap().unwrap(), b"value");
}
