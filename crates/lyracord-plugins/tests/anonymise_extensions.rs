//! Which part of an upload's name stays as its type.

mod common;

use common::{FakeHost, assert_one_warning, naming_plugin, rename, with_style};

#[test]
fn keeps_the_extension() {
    let long = format!("{}.png", "é".repeat(10_000));
    let twenty = format!("x.{}", "y".repeat(20));
    let twenty_kept = format!("00000000.{}", "y".repeat(20));
    let twenty_one = format!("x.{}", "y".repeat(21));
    for (name, expected) in [
        ("photo.png", "00000000.png"),
        ("photo.tar.gz", "00000000.tar.gz"),
        ("A.B.TAR.XZ", "00000000.TAR.XZ"),
        ("my.holiday.photo.JPG", "00000000.JPG"),
        (".secret.txt", "00000000.txt"),
        ("notes.txt~", "00000000.txt~"),
        ("main.c++", "00000000.c++"),
        ("tar.gz", "00000000.gz"),
        ("😀 résumé – Zoë 東京.pdf", "00000000.pdf"),
        (long.as_str(), "00000000.png"),
        ("job.sublime-workspace", "00000000.sublime-workspace"),
        ("猫.文档", "00000000.文档"),
        ("a.überlang", "00000000.überlang"),
        (twenty.as_str(), twenty_kept.as_str()),
        ("backup.001", "00000000.001"),
        // No extension: the name is protected whole.
        ("README", "00000000"),
        (".env", "00000000"),
        ("name.", "00000000"),
        ("..", "00000000"),
        ("Report v2. final draft", "00000000"),
        ("Dr. Smith notes", "00000000"),
        ("v1.2 final", "00000000"),
        ("Dr.Smith", "00000000"),
        ("notes.Final", "00000000"),
        (twenty_one.as_str(), "00000000"),
        ("a.b\u{202e}gnp", "00000000"),
        ("a.p\u{301}ng", "00000000"),
        ("../../etc/passwd", "00000000"),
        ("a.b/c", "00000000"),
        ("a.b\\c", "00000000"),
    ] {
        assert_eq!(
            rename(&FakeHost::default(), name),
            expected,
            "name: {name:?}"
        );
    }
}

#[test]
fn every_style_keeps_long_and_unicode_extensions() {
    let fixed = with_style("fixed");
    for (values, stem) in [
        (FakeHost::default(), "00000000"),
        (fixed, "file"),
        (with_style("timestamp"), "1798714800000"),
    ] {
        for (name, kept) in [
            (
                "SPOILER_job.sublime-workspace",
                "SPOILER_{}.sublime-workspace",
            ),
            ("SPOILER_猫.文档", "SPOILER_{}.文档"),
        ] {
            assert_eq!(rename(&values, name), kept.replace("{}", stem), "{name}");
        }
    }
}

#[test]
fn a_listed_type_stays_in_any_case() {
    for (name, expected) in [
        ("IMG_1031.Jpg", "00000000.Jpg"),
        ("report.Pdf", "00000000.Pdf"),
        ("My Book.ePub", "00000000.ePub"),
        ("backup.tar.Gz", "00000000.tar.Gz"),
        ("backup.Tar.gz", "00000000.Tar.gz"),
        ("SPOILER_vacation.JpEg", "SPOILER_00000000.JpEg"),
        ("photo.HEIC", "00000000.HEIC"),
        ("Dr.Smith.pdf", "00000000.pdf"),
        ("Consultation with Dr.SMITH.docx", "00000000.docx"),
        ("my helper.user.js", "00000000.user.js"),
        ("logs.TAR.ZST", "00000000.TAR.ZST"),
        ("Holiday 2026.mp4", "00000000.mp4"),
    ] {
        assert_eq!(
            rename(&FakeHost::default(), name),
            expected,
            "name: {name:?}"
        );
    }
}

#[test]
fn title_words_never_become_a_type() {
    let names = [
        "SPOILER_Consultation with Dr.SMITH",
        "Notes for Prof.GARCIA",
        "Dr.田中",
        "Dr.LI",
        "with Dr.li",
        "Prof.garcia",
        "Letter to Mme.dupont",
        "call with Mr.smith",
        "notes for meeting.final",
    ];
    for (values, stem) in [
        (FakeHost::default(), "00000000"),
        (with_style("fixed"), "file"),
        (with_style("timestamp"), "1798714800000"),
    ] {
        for name in names {
            let spoiler = if name.starts_with("SPOILER_") {
                "SPOILER_"
            } else {
                ""
            };
            assert_eq!(rename(&values, name), format!("{spoiler}{stem}"), "{name}");
        }
    }
}

#[test]
fn a_bad_word_still_hides_title_words() {
    let values = with_style("fixed");
    values.set(&naming_plugin(), "word", "bad.word");
    assert_eq!(
        rename(&values, "SPOILER_Consultation with Dr.SMITH"),
        "SPOILER_00000000"
    );
    assert_one_warning(&values, "Word", "bad.word");
}

/// The four ways a name is chosen: random, the fixed word, the time, and random after a bad word.
fn every_style() -> [(FakeHost, &'static str); 4] {
    let bad_word = with_style("fixed");
    bad_word.set(&naming_plugin(), "word", "bad.word");
    [
        (FakeHost::default(), "00000000"),
        (with_style("fixed"), "file"),
        (with_style("timestamp"), "1798714800000"),
        (bad_word, "00000000"),
    ]
}

#[test]
fn types_that_are_also_names_follow_their_case() {
    for (values, stem) in every_style() {
        for (name, ending) in [
            // After a title, no ending stays, listed or not.
            ("SPOILER_Consultation with Dr.Avi", ""),
            ("Letter for Dr.Amr", ""),
            ("Notes for Prof.Nix", ""),
            ("Call with Ms.Tiff", ""),
            ("Dr.png", ""),
            ("lunch with dr.avi", ""),
            // A type after the name still stays.
            ("Dr.Avi.pdf", ".pdf"),
            ("Notes for Dr.Avi.Pdf", ".Pdf"),
            ("Case notes Dr.Avi.docx", ".docx"),
            // With spaces, a type that is also a name stays in lower or upper case only.
            ("holiday video.avi", ".avi"),
            ("HOLIDAY VIDEO.AVI", ".AVI"),
            ("Consultation with Avi.Avi", ""),
            ("lunch with.Avi", ""),
            ("my notes.Bash", ""),
            ("old scans.Tiff", ""),
            ("my notes.aVi", ""),
            // Without spaces, a listed type stays in any case, as a camera writes it.
            ("IMG_0001.Avi", ".Avi"),
            ("MVI_0001.TiFF", ".TiFF"),
            // The case the rule cannot tell apart, documented on `extension`.
            ("lunch with.avi", ".avi"),
        ] {
            let spoiler = if name.starts_with("SPOILER_") {
                "SPOILER_"
            } else {
                ""
            };
            let expected = format!("{spoiler}{stem}{ending}");
            assert_eq!(rename(&values, name), expected, "{name}");
        }
        values.take_logs();
    }
}

#[test]
fn an_unlisted_lowercase_ending_without_spaces_stays() {
    // The case the rule cannot tell apart, documented on `extension`.
    assert_eq!(
        rename(&FakeHost::default(), "meeting.smith"),
        "00000000.smith"
    );
}
