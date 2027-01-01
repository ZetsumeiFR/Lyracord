//! The exit codes of `lyracord check`, which scripts rely on.

use std::path::Path;
use std::process::{Command, Output};

const LYRACORD: &str = env!("CARGO_BIN_EXE_lyracord");

fn check(arguments: &[&str]) -> Output {
    let mut command = Command::new(LYRACORD);
    command.arg("check").args(arguments);
    command.output().expect("lyracord runs")
}

#[test]
fn a_site_that_is_not_ready_exits_with_1() {
    let output = check(&[LYRACORD]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    // The sites, the heading, what they share, and the end of the last line.
    let lines = output.stdout.split(|byte| *byte == b'\n').count();
    assert_eq!(lines, 8 + 1 + 3 + 1);
    assert_eq!(output.stderr, b"");

    let output = check(&["--json", "--require", "typing,ui", LYRACORD]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let answer: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(answer["sites"].as_array().map(Vec::len), Some(8));
    assert_eq!(answer["shared"].as_array().map(Vec::len), Some(3));
}

#[test]
fn an_unknown_site_exits_with_2() {
    for sites in ["typing,typo", "", "typing,", "allocator", "typing,frame"] {
        let output = check(&["--require", sites, LYRACORD]);
        assert_eq!(output.status.code(), Some(2), "{sites:?}: {output:?}");
        assert_eq!(output.stdout, b"", "{sites:?}");
    }
}

#[test]
fn a_file_that_cannot_be_read_exits_with_3() {
    let folder = tempfile::tempdir().expect("a folder");
    let text = folder.path().join("text");
    std::fs::write(&text, "no program").expect("a file");
    let cut = folder.path().join("cut");
    let program = std::fs::read(LYRACORD).expect("the program");
    std::fs::write(&cut, &program[..4096]).expect("a file");
    let absent = folder.path().join("absent");
    for path in [&text, &cut, &absent, folder.path()] {
        let path: &Path = path;
        for more in [&["--json"][..], &[]] {
            let mut arguments = vec![path.to_str().expect("UTF-8")];
            arguments.extend(more);
            let output = check(&arguments);
            assert_eq!(output.status.code(), Some(3), "{path:?}: {output:?}");
            assert_eq!(output.stdout, b"", "{path:?}");
            assert!(output.stderr.starts_with(b"error: "), "{path:?}");
        }
    }
}

/// Reading it would take all memory. The file has no content on the disk.
#[test]
fn a_file_above_the_limit_exits_with_3_unread() {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("large");
    let file = std::fs::File::create(&path).expect("a file");
    file.set_len((2 << 30) + 1).expect("a file with a hole");
    let output = check(&[path.to_str().expect("UTF-8")]);
    assert_eq!(output.status.code(), Some(3), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("larger than 2 GiB"), "{error}");
}

/// An answer nobody received is no answer.
#[test]
#[cfg(target_os = "linux")]
fn a_result_that_cannot_be_printed_exits_with_3() {
    let full = std::fs::File::options().write(true).open("/dev/full");
    let status = Command::new(LYRACORD)
        .args(["check", LYRACORD])
        .stdout(full.expect("a device that is always full"))
        .stderr(std::process::Stdio::null())
        .status();
    assert_eq!(status.expect("lyracord runs").code(), Some(3));
}
