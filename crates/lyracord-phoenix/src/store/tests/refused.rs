//! Packages that are refused, or that hold unusual entries, and what is left of them.

use tar::{Builder, EntryType, Header};

use super::fixture::{Fixture, LINUX};
use super::permission::update;
use super::safety::selected;
use super::*;
use crate::checkpoint::{count_examined, run_until};
use crate::test_support::{Fault, Reply, compress};

/// An entry of a package: its type, its name, and its contents or the target of the link.
pub type Entry<'a> = (EntryType, &'a [u8], &'a str);

pub fn package(entries: &[Entry]) -> Vec<u8> {
    let mut archive = Builder::new(Vec::new());
    let main = LINUX.main_binary().as_bytes();
    for (kind, name, text) in [(EntryType::Regular, main, "8")].iter().chain(entries) {
        let is_link = matches!(kind, EntryType::Symlink | EntryType::Link);
        let data = if is_link { "" } else { text };
        let mut header = Header::new_gnu();
        header.set_entry_type(*kind);
        header.set_mode(0o644);
        header.set_size(data.len().try_into().unwrap());
        let short = &name[..name.len().min(100)];
        header.as_old_mut().name[..short.len()].copy_from_slice(short);
        if is_link {
            header.as_old_mut().linkname[..text.len()].copy_from_slice(text.as_bytes());
        }
        header.set_cksum();
        if name.len() > 100 || name.contains(&0) {
            let mut long = Header::new_gnu();
            long.set_entry_type(EntryType::GNULongName);
            long.set_size(name.len().try_into().unwrap());
            long.set_cksum();
            archive.append(&long, *name).unwrap();
        }
        archive.append(&header, data.as_bytes()).unwrap();
    }
    compress(&archive.into_inner().unwrap())
}

/// Offers the package as build 8 to a store that has build 7.
fn fetch_with(entries: &[Entry]) -> (Fixture, Result<Fetched, Error>) {
    let fixture = Fixture::new();
    update(&fixture, &[7], OldBuilds::Remove);
    let package = package(entries);
    fixture.serve(&fixture.manifest(8, &package), Reply::ok(package));
    let result = fixture.fetch();
    (fixture, result)
}

#[test]
fn a_refused_package_leaves_nothing_and_does_not_block_the_next_fetch() {
    const FILE: EntryType = EntryType::Regular;
    let long = [b"files/", &[b'a'; 300][..]].concat();
    let cases: [&[Entry]; 11] = [
        &[(FILE, b"files/a", "1"), (FILE, b"files/a/b", "2")],
        &[(FILE, b"files/a", "1"), (FILE, b"files/a", "2")],
        &[
            (FILE, b"files/a", "1"),
            (EntryType::Directory, b"files/a", ""),
        ],
        &[
            (FILE, b"files/a", "1"),
            (EntryType::Symlink, b"files/a", "bin"),
        ],
        &[
            (FILE, b"files/a", "1"),
            (EntryType::Link, b"files/a", LINUX.main_binary()),
        ],
        &[(FILE, &long, "")],
        &[(FILE, b"a\0b", "")],
        &[(FILE, b"files/\x1b[31mred", "")],
        &[(FILE, b"package/x", "")],
        &[(FILE, b"build.json/x", "")],
        &[(EntryType::Symlink, b"files/up", "bin/../../..")],
    ];
    for entries in cases {
        let (fixture, result) = fetch_with(entries);
        result.unwrap_err();
        assert_eq!(selected(&fixture).0, "7", "{entries:?}");
        assert_eq!(fixture.names(), ["2.0.7"], "{entries:?}");

        update(&fixture, &[9], OldBuilds::Remove);
        assert_eq!(selected(&fixture).0, "9", "{entries:?}");
    }
}

#[test]
fn links_are_removed_with_their_build() {
    let (fixture, result) = fetch_with(&[
        (EntryType::Regular, b"files/t/x", "1"),
        (EntryType::Symlink, b"files/folder", "t"),
        (EntryType::Symlink, b"files/file", "t/x"),
        (EntryType::Link, b"files/hard", "files/t/x"),
    ]);
    result.unwrap();

    for build in [9, 10] {
        fixture.publish(build);
        assert_eq!(fixture.fetch().unwrap().notices, []);
    }
    assert_eq!(fixture.names(), ["2.0.10", "2.0.9"]);
}

#[test]
fn a_manifest_that_stops_halfway_is_reported_as_interrupted() {
    let fixture = Fixture::new();
    let mut reply = Reply::ok(fixture.manifest(7, b"").to_string());
    reply.fault = Some(Fault::Cut { after: 20 });
    fixture.server.serve("/manifest", reply);

    let error = fixture.fetch().unwrap_err();

    assert!(matches!(error, Error::Interrupted { .. }), "{error:?}");
}

#[test]
fn links_to_the_files_of_the_store_are_refused() {
    for name in ["created.jsonl", "package", "build.json"] {
        let to_name = format!("../{name}");
        for entry in [
            (EntryType::Link, &b"files/link"[..], name),
            (EntryType::Symlink, b"files/link", &to_name),
        ] {
            // A copy of the growing journal would never end, so a stop decides.
            let result = run_until(1000, || fetch_with(&[entry]).1);
            let error = result.expect("the copy does not end").unwrap_err();
            assert!(matches!(error, Error::UnsafeLink { .. }), "{error:?}");
        }
    }
}

#[test]
fn the_work_for_a_build_grows_no_faster_than_the_build() {
    let work = |count: usize| {
        let names: Vec<_> = (0..count)
            .map(|index| format!("files/{index}/file").into_bytes())
            .collect();
        let entries: Vec<Entry> = names
            .iter()
            .map(|name| (EntryType::Regular, &name[..], ""))
            .collect();
        count_examined(|| {
            let (fixture, result) = fetch_with(&entries);
            result.unwrap();
            update(&fixture, &[9, 10], OldBuilds::Remove);
            assert_eq!(fixture.names(), ["2.0.10", "2.0.9"]);
        })
    };
    let (small, large) = (work(100), work(400));
    assert!(large < 5 * small, "{small} for 100 files, {large} for 400");
}

#[test]
fn paths_with_too_many_levels_are_refused_before_anything_is_unpacked() {
    let path = |levels: usize| ["a/".repeat(levels - 1), "a".to_owned()].concat();
    let (_fixture, result) = fetch_with(&[(EntryType::Regular, path(64).as_bytes(), "")]);
    result.unwrap();

    let (fixture, result) = fetch_with(&[(EntryType::Regular, path(65).as_bytes(), "")]);
    let error = result.unwrap_err();
    assert!(matches!(error, Error::TooManyLevels { .. }), "{error:?}");
    assert_eq!(fixture.names(), ["2.0.7"]);
}

#[test]
fn text_of_a_package_reaches_no_error_message_unescaped() {
    for field in ["size", "mode", "cksum"] {
        for text in ["\u{1b}[31mzz\u{7}", "\u{202e}zz"] {
            let mut header = Header::new_gnu();
            header.set_path(format!("files/{text}")).unwrap();
            header.set_mode(0o644);
            header.set_size(0);
            header.set_cksum();
            let old = header.as_old_mut();
            let bytes = match field {
                "size" => &mut old.size[..],
                "mode" => &mut old.mode[..],
                _ => &mut old.cksum[..],
            };
            bytes.fill(b'z');
            if field != "cksum" {
                header.set_cksum();
            }
            let mut archive = Builder::new(Vec::new());
            archive.append(&header, &b""[..]).unwrap();
            let package = compress(&archive.into_inner().unwrap());
            let fixture = Fixture::new();
            fixture.serve(&fixture.manifest(8, &package), Reply::ok(package));

            let error = fixture.fetch().unwrap_err();

            let mut cause: Option<&dyn std::error::Error> = Some(&error);
            while let Some(error) = cause {
                let shown = error.to_string();
                let harmless = |char: char| !char.is_control() && char != '\u{202e}';
                assert!(shown.chars().all(harmless), "{field}: {shown:?}");
                cause = error.source();
            }
        }
    }
}
