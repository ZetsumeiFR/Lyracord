use std::fs;
use std::time::Duration;

use serde_json::{Value, json};

use super::*;
use crate::test_support::{Fault, Reply, compress};
use fixture::{Fixture, LINUX, package_of, package_with};

mod copies;
mod fixture;
mod kills;
mod permission;
mod recovery;
mod refused;
mod safety;

#[test]
fn a_fetched_build_is_complete_and_knows_its_publication_date() {
    let fixture = Fixture::new();
    let package = package_with(LINUX, "7");
    let manifest = fixture.manifest(7, &package);
    let mut reply = Reply::ok(package);
    let date = "Wed, 23 Dec 2026 15:29:42 GMT".to_owned();
    reply.headers.push(("Last-Modified", date));
    fixture.serve(&manifest, reply);

    let fetched = fixture.fetch().unwrap();

    assert!(fetched.downloaded);
    assert_eq!(fixture.builds(), ["7"]);
    assert_eq!(fixture.names(), ["2.0.7"]);
    // Read back from the store, not from the download.
    let build = fixture.store.builds(LINUX).unwrap().remove(0);
    assert_eq!(build, fetched.build);
    let two_days_later = UNIX_EPOCH + Duration::from_secs(1_798_039_782 + 2 * 86_400);
    let age = build.time_since_publication(two_days_later).unwrap();
    assert_eq!(age, Duration::from_secs(2 * 86_400));
}

#[test]
fn each_platform_has_its_own_manifest_and_builds() {
    let fixture = Fixture::new();
    let package = package_with(Platform::MacosArm64, "7");
    fixture.serve(&fixture.manifest(7, &package), Reply::ok(package));

    let fetched = fixture
        .store
        .fetch(Platform::MacosArm64, OldBuilds::Remove)
        .unwrap();

    assert!(fetched.build.main_binary().is_file());
    assert!(fixture.store.builds(LINUX).unwrap().is_empty());
    let requests = fixture.server.requests();
    assert!(
        requests[0].starts_with("GET /manifest?platform=osx&arch=arm64&channel=stable "),
        "{}",
        requests[0]
    );
}

#[test]
fn a_wrong_hash_is_refused_before_unpacking() {
    let fixture = Fixture::new();
    let good = package_with(LINUX, "7");
    let forged = vec![0xff; good.len()];
    fixture.serve(&fixture.manifest(7, &good), Reply::ok(forged));

    let error = fixture.fetch().unwrap_err();

    // Unpacking first would have reported an unreadable archive.
    assert!(matches!(error, Error::WrongHash { .. }), "{error:?}");
    assert!(fixture.names().is_empty());
}

#[test]
fn a_package_of_another_size_is_refused() {
    let fixture = Fixture::new();
    let package = package_with(LINUX, "7");
    let manifest = fixture.manifest(7, &package);

    let mut longer = package.clone();
    longer.extend([0; 100_000]);
    fixture.serve(&manifest, Reply::ok(longer));
    let error = fixture.fetch().unwrap_err();
    assert!(matches!(error, Error::PackageTooLarge { .. }), "{error:?}");

    fixture.serve(&manifest, Reply::ok(&package[1..]));
    let error = fixture.fetch().unwrap_err();
    assert!(matches!(error, Error::PackageTooShort { .. }), "{error:?}");
    assert!(fixture.names().is_empty());
}

#[test]
fn repeated_interruptions_leave_the_old_build_usable() {
    let fixture = Fixture::new();
    fixture.publish(7);
    fixture.fetch().unwrap();
    let package = package_with(LINUX, "8");
    let mut reply = Reply::ok(package.clone());
    reply.fault = Some(Fault::Cut {
        after: package.len() / 2,
    });
    fixture.serve(&fixture.manifest(8, &package), reply);

    for _ in 0..3 {
        let error = fixture.fetch().unwrap_err();
        println!("refused: {error}; in the store: {:?}", fixture.names());
        assert!(matches!(error, Error::Interrupted { .. }), "{error:?}");
        assert_eq!(fixture.names(), ["2.0.7"]);
        assert_eq!(fixture.builds(), ["7"]);
    }

    fixture.publish(8);
    fixture.fetch().unwrap();
    assert_eq!(fixture.builds(), ["8", "7"]);
}

#[test]
fn a_hostile_archive_leaves_no_version_folder() {
    let fixture = Fixture::new();
    let mut archive = tar::Builder::new(Vec::new());
    let mut header = tar::Header::new_ustar();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_size(0);
    archive
        .append_link(&mut header, "files/link", "/etc/passwd")
        .unwrap();
    let package = compress(&archive.into_inner().unwrap());
    fixture.serve(&fixture.manifest(7, &package), Reply::ok(package));

    let error = fixture.fetch().unwrap_err();

    assert!(matches!(error, Error::UnsafeLink { .. }), "{error:?}");
    assert!(fixture.names().is_empty());
}

#[test]
fn a_package_without_the_main_binary_is_refused() {
    let fixture = Fixture::new();
    let package = package_of("files/readme", "7");
    fixture.serve(&fixture.manifest(7, &package), Reply::ok(package));

    let error = fixture.fetch().unwrap_err();

    assert!(matches!(error, Error::NoMainBinary(_)), "{error:?}");
    assert!(fixture.names().is_empty());
}

#[test]
fn an_unusable_manifest_is_refused() {
    let fixture = Fixture::new();
    let good = fixture.manifest(7, &package_with(LINUX, "7"));
    let with = |field: &str, value: Value| {
        let mut manifest = good.clone();
        manifest["full"][field] = value;
        manifest.to_string()
    };
    for manifest in [
        String::new(),
        "<html>".to_owned(),
        "{}".to_owned(),
        good.to_string()[..60].to_owned(),
        with("host_version", json!([2, 0])),
        with("host_version", json!(["..", "..", "evil"])),
        with("host_version", json!([2, 0, -1])),
        with("package_sha256", json!("abc")),
        with("package_sha256", json!("g".repeat(64))),
        with("package_size", json!(0)),
        with("package_size", json!(u64::MAX)),
        with("url", json!("full.distro")),
        format!("{}{good}", " ".repeat(2 * 1024 * 1024)),
    ] {
        fixture.server.serve("/manifest", Reply::ok(&*manifest));
        let error = fixture.fetch().unwrap_err();
        assert!(matches!(error, Error::Manifest(_)), "{error:?}");
    }
    let foreign = with("url", json!("https://discord.com.example.org/full.distro"));
    fixture.server.serve("/manifest", Reply::ok(foreign));
    let error = fixture.fetch().unwrap_err();
    assert!(matches!(error, Error::AddressNotAllowed(_)), "{error:?}");
    assert_eq!(fixture.downloads(), 0);
    assert!(fixture.names().is_empty());
}

#[test]
fn a_stored_build_is_not_downloaded_again() {
    let fixture = Fixture::new();
    fixture.publish(7);
    let first = fixture.fetch().unwrap();

    let second = fixture.fetch().unwrap();

    assert!(!second.downloaded);
    assert_eq!(second.build, first.build);
    assert_eq!(fixture.downloads(), 1);
}

#[test]
fn a_damaged_build_is_not_offered_and_is_replaced() {
    let fixture = Fixture::new();
    fixture.publish(7);
    fixture.fetch().unwrap();
    for damage in ["build.json", LINUX.main_binary()] {
        let build = fixture.store.builds(LINUX).unwrap().remove(0);
        fs::remove_file(build.folder().join(damage)).unwrap();
        assert!(fixture.builds().is_empty());

        assert!(fixture.fetch().unwrap().downloaded);
        assert_eq!(fixture.builds(), ["7"]);
    }
}

#[test]
fn a_version_published_again_with_other_contents_is_replaced() {
    let fixture = Fixture::new();
    let first = package_with(LINUX, "first");
    fixture.serve(&fixture.manifest(7, &first), Reply::ok(first));
    fixture.fetch().unwrap();
    fixture.publish(7);

    fixture.fetch().unwrap();

    assert_eq!(fixture.builds(), ["7"]);
}

#[test]
fn a_second_fetch_at_the_same_time_is_refused() {
    let fixture = Fixture::new();
    fixture.publish(7);
    let shelf = Shelf {
        platform: LINUX,
        folder: fixture.shelf(),
    };
    fs::create_dir_all(&shelf.folder).unwrap();
    let lock = shelf.lock().unwrap();
    assert!(matches!(fixture.fetch().unwrap_err(), Error::Busy(_)));

    drop(lock);
    fixture.fetch().unwrap();
}

#[test]
fn only_the_current_and_the_previous_build_are_kept() {
    let fixture = Fixture::new();
    for build in [7, 8, 9] {
        fixture.publish(build);
        fixture.fetch().unwrap();
    }
    // Compared as numbers: as text, 10 would be the oldest.
    fixture.publish(10);
    fixture.fetch().unwrap();

    assert_eq!(fixture.builds(), ["10", "9"]);
    assert_eq!(fixture.names(), ["2.0.10", "2.0.9"]);
}

#[test]
fn a_build_that_discord_goes_back_to_is_kept() {
    let fixture = Fixture::new();
    for build in [8, 9, 7] {
        fixture.publish(build);
        fixture.fetch().unwrap();
    }
    assert_eq!(fixture.builds(), ["9", "7"]);
}

#[test]
fn an_old_build_kept_for_tests_holds_only_its_main_binary() {
    let fixture = Fixture::new();
    for build in [7, 8, 9] {
        fixture.publish(build);
        fixture
            .store
            .fetch(LINUX, OldBuilds::KeepMainBinary)
            .unwrap();
    }

    assert_eq!(fixture.builds(), ["9", "8"]);
    assert_eq!(fixture.names(), ["2.0.7", "2.0.8", "2.0.9"]);
    let files = safety::files_in(&fixture.shelf());
    let kept: Vec<_> = files
        .iter()
        .filter(|(path, _)| path.to_string_lossy().contains("/2.0.7-"))
        .filter(|(path, _)| !path.ends_with("build.json"))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert!(kept[0].0.ends_with("files/bin/discord-phoenix"));
    assert_eq!(kept[0].1, "7");
}
