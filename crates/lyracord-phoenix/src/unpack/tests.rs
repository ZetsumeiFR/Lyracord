use std::fs;
use std::os::unix::fs::PermissionsExt;

use tar::{Builder, Header};
use tempfile::TempDir;

use super::*;
use crate::archive::list;
use crate::test_support::compress;

const SMALL: Limits = Limits {
    entries: 10,
    bytes: 4096,
    names: 4096,
};

/// An archive builder that, unlike `tar`'s, accepts any name.
struct Archive(Builder<Vec<u8>>);

impl Archive {
    fn new() -> Self {
        Self(Builder::new(Vec::new()))
    }

    fn entry(mut self, kind: EntryType, name: &str, link: &str, data: &[u8]) -> Self {
        let mut header = Header::new_ustar();
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.as_old_mut().linkname[..link.len()].copy_from_slice(link.as_bytes());
        header.set_entry_type(kind);
        header.set_mode(0o644);
        header.set_size(data.len().try_into().unwrap());
        header.set_cksum();
        self.0.append(&header, data).unwrap();
        self
    }

    fn file(self, name: &str, data: &[u8]) -> Self {
        self.entry(EntryType::Regular, name, "", data)
    }

    fn link(self, name: &str, target: &str) -> Self {
        self.entry(EntryType::Symlink, name, target, b"")
    }

    fn hard_link(self, name: &str, target: &str) -> Self {
        self.entry(EntryType::Link, name, target, b"")
    }

    /// Unpacks into `tree` in a folder that also holds a file no archive may reach.
    fn unpack(self) -> (TempDir, Result<(), Error>) {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("outside"), "untouched").unwrap();
        fs::create_dir(folder.path().join("tree")).unwrap();
        let tar = self.0.into_inner().unwrap();
        let mut tree = Workspace::new(&folder.path().join("tree")).unwrap();
        let result = unpack(&*compress(&tar), &mut tree, SMALL);
        assert_eq!(
            fs::read_to_string(folder.path().join("outside")).unwrap(),
            "untouched"
        );
        let mut names: Vec<_> = fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["outside", "tree"], "something was written outside");
        (folder, result)
    }

    fn refusal(self) -> Error {
        self.unpack().1.unwrap_err()
    }
}

#[test]
fn files_folders_and_inner_links_are_unpacked() {
    let (folder, result) = Archive::new()
        .link("app/Current", "versions/A")
        .entry(EntryType::Directory, "app/empty/", "", b"")
        .file("./app/versions/A/data", b"content")
        .hard_link("app/same", "app/versions/A/data")
        .unpack();
    result.unwrap();

    let app = folder.path().join("tree/app");
    assert_eq!(fs::read(app.join("Current/data")).unwrap(), b"content");
    assert_eq!(fs::read(app.join("same")).unwrap(), b"content");
    assert!(app.join("empty").is_dir());
}

#[test]
fn only_the_execute_permission_is_taken_from_the_archive() {
    let mut archive = Archive::new();
    for (name, mode) in [("program", 0o6777), ("data", 0o666)] {
        let mut header = Header::new_ustar();
        header.set_mode(mode);
        header.set_size(0);
        archive.0.append_data(&mut header, name, &b""[..]).unwrap();
    }
    let (folder, result) = archive.unpack();
    result.unwrap();

    let mode = |name: &str| {
        let path = folder.path().join("tree").join(name);
        fs::metadata(path).unwrap().permissions().mode() & 0o7777
    };
    assert_eq!((mode("program"), mode("data")), (0o755, 0o644));
}

#[test]
fn paths_outside_the_tree_are_refused() {
    for name in ["/tmp/lyracord-evil", "../evil", "a/../../evil", "a/..", ""] {
        let error = Archive::new().file(name, b"evil").refusal();
        assert!(matches!(error, Error::UnsafePath(_)), "{name}: {error:?}");
    }
}

#[test]
fn symbolic_links_out_of_the_tree_are_refused() {
    for target in [
        "/etc/passwd",
        "../outside",
        "x/../../outside",
        "missing",
        "",
    ] {
        let error = Archive::new().link("link", target).refusal();
        assert!(
            matches!(error, Error::UnsafeLink { .. }),
            "{target}: {error:?}"
        );
    }
}

#[test]
fn a_link_that_leaves_and_reenters_the_tree_is_refused() {
    let error = Archive::new()
        .file("file", b"")
        .link("link", "../tree/file")
        .refusal();
    assert!(matches!(error, Error::UnsafeLink { .. }), "{error:?}");
}

#[test]
fn a_link_that_escapes_through_another_link_is_refused() {
    let error = Archive::new()
        .file("a/b/file", b"")
        .link("a/b/up", "../..")
        .link("escape", "a/b/up/../outside")
        .refusal();
    assert!(matches!(error, Error::UnsafeLink { .. }), "{error:?}");
}

#[test]
fn nothing_is_written_through_a_link() {
    let error = Archive::new()
        .file("folder/file", b"")
        .link("link", "folder")
        .file("link/file", b"evil")
        .refusal();
    assert!(matches!(error, Error::Io { .. }), "{error:?}");
}

#[test]
fn hard_links_out_of_the_tree_are_refused() {
    for target in ["/etc/passwd", "../outside", "missing"] {
        let error = Archive::new().hard_link("link", target).refusal();
        assert!(
            matches!(error, Error::UnsafePath(_) | Error::UnsafeLink { .. }),
            "{target}: {error:?}"
        );
    }
}

#[test]
fn special_files_are_refused() {
    for kind in [
        EntryType::Fifo,
        EntryType::Char,
        EntryType::Block,
        EntryType::GNUSparse,
    ] {
        let error = Archive::new().entry(kind, "special", "", b"").refusal();
        assert!(
            matches!(error, Error::UnsupportedEntry { .. } | Error::Archive(_)),
            "{kind:?}: {error:?}"
        );
    }
}

#[test]
fn a_repeated_path_is_refused() {
    let error = Archive::new().file("a", b"1").file("a", b"2").refusal();
    assert!(matches!(error, Error::Io { .. }), "{error:?}");
}

#[test]
fn too_many_entries_are_refused() {
    let archive = (0..=SMALL.entries).fold(Archive::new(), |archive, index| {
        archive.file(&index.to_string(), b"")
    });
    assert!(matches!(archive.refusal(), Error::TooManyEntries { .. }));
}

#[test]
fn too_much_data_is_refused() {
    let half = [0; 2049];
    let error = Archive::new().file("a", &half).file("b", &half).refusal();
    assert!(matches!(error, Error::UnpackedTooLarge { .. }), "{error:?}");
}

#[test]
fn an_oversized_name_record_is_refused_without_being_loaded() {
    let name = vec![b'a'; 8 * 1024 * 1024];
    let error = Archive::new()
        .entry(EntryType::GNULongName, "long", "", &name)
        .file("a", b"")
        .refusal();
    assert!(matches!(error, Error::UnpackedTooLarge { .. }), "{error:?}");
}

#[test]
fn a_name_that_no_system_accepts_is_refused_without_being_loaded() {
    let name = vec![b'a'; 64 * 1024];
    let error = Archive::new()
        .entry(EntryType::GNULongName, "long", "", &name)
        .file("a", b"")
        .refusal();
    // The limits of this test do not stop it: the archive is allowed to hold this many bytes.
    assert!(matches!(error, Error::UnpackedTooLarge { .. }), "{error:?}");
}

#[test]
fn a_truncated_archive_is_refused() {
    let tar = Archive::new().file("a", &[7; 2000]).0.into_inner().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let error = unpack(
        &*compress(&tar[..1500]),
        &mut Workspace::new(folder.path()).unwrap(),
        SMALL,
    )
    .unwrap_err();
    assert!(matches!(error, Error::Archive(_)), "{error:?}");
}

#[test]
fn bytes_that_are_not_brotli_are_refused() {
    let folder = tempfile::tempdir().unwrap();
    let error = unpack(
        &[0xff; 600][..],
        &mut Workspace::new(folder.path()).unwrap(),
        SMALL,
    )
    .unwrap_err();
    assert!(matches!(error, Error::Archive(_)), "{error:?}");
}

#[test]
fn control_characters_in_names_are_refused() {
    for name in ["a\u{1b}[31mb", "a\nb", "a\u{7f}"] {
        let error = Archive::new().file(name, b"").refusal();
        assert!(matches!(error, Error::UnprintableName(_)), "{error:?}");
    }
}

#[test]
fn copies_made_by_hard_links_count_towards_the_size_limit() {
    let archive = Archive::new().file("a", &[7; 2000]);
    let archive = ["b", "c", "d"]
        .iter()
        .fold(archive, |archive, name| archive.hard_link(name, "a"));
    let error = archive.refusal();
    assert!(matches!(error, Error::UnpackedTooLarge { .. }), "{error:?}");
}

#[test]
fn names_that_are_too_long_together_are_refused() {
    let limits = Limits {
        names: 100,
        ..SMALL
    };
    let folder = tempfile::tempdir().unwrap();
    let archive = (0..5).fold(Archive::new(), |archive, index| {
        archive.file(&format!("{index}{}", "a".repeat(30)), b"")
    });
    let package = compress(&archive.0.into_inner().unwrap());

    let mut tree = Workspace::new(folder.path()).unwrap();
    let error = unpack(&*package, &mut tree, limits).unwrap_err();

    assert!(matches!(error, Error::NamesTooLong { .. }), "{error:?}");
}

#[test]
fn files_and_copies_share_one_size_limit_that_is_checked_before_unpacking() {
    // Neither the files nor the copies alone exceed the limit of 4096 bytes.
    let archive = Archive::new()
        .file("a", &[7; 1500])
        .hard_link("b", "a")
        .file("c", &[7; 1500]);
    let package = compress(&archive.0.into_inner().unwrap());

    let error = list(&*package, SMALL).unwrap_err();
    assert!(matches!(error, Error::UnpackedTooLarge { .. }), "{error:?}");
    let folder = tempfile::tempdir().unwrap();
    let mut tree = Workspace::new(folder.path()).unwrap();
    let error = unpack(&*package, &mut tree, SMALL).unwrap_err();
    assert!(matches!(error, Error::UnpackedTooLarge { .. }), "{error:?}");
}

#[test]
fn folders_that_only_appear_in_paths_count_as_entries() {
    // Two entries, but ten folders.
    let archive = Archive::new()
        .file("a/b/c/d/e/file", b"")
        .file("f/g/h/i/j/file", b"");
    let error = archive.refusal();
    assert!(matches!(error, Error::TooManyEntries { .. }), "{error:?}");
}
