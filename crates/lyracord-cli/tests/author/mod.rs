//! A plugin author at a terminal: folders, files and commands.
// Not every test file uses every helper.
#![allow(dead_code)]

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Author {
    folder: tempfile::TempDir,
}

pub struct Said {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

impl Author {
    pub fn new() -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
        }
    }

    pub fn path(&self, inside: &str) -> PathBuf {
        self.folder.path().join(inside)
    }

    pub fn write(&self, inside: &str, text: impl AsRef<[u8]>) {
        let path = self.path(inside);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn change(&self, inside: &str, from: &str, to: &str) {
        let text = fs::read_to_string(self.path(inside)).unwrap();
        assert!(text.contains(from), "{inside} has no {from:?}: {text}");
        self.write(inside, text.replace(from, to));
    }

    pub fn lyracord<Argument: AsRef<OsStr>>(
        &self,
        folder: &str,
        arguments: impl IntoIterator<Item = Argument>,
    ) -> Said {
        let mut command = Command::new(env!("CARGO_BIN_EXE_lyracord"));
        run(command.args(arguments).current_dir(self.path(folder)))
    }

    /// A project from the template, with this source.
    pub fn project(&self, id: &str, source: &str) {
        let said = self.lyracord("", ["plugin", "new", id]);
        assert!(said.ok, "{}", said.err);
        self.write(&format!("{id}/src/lib.rs"), source);
    }

    pub fn build(&self, id: &str) -> Said {
        self.lyracord(id, ["plugin", "build"])
    }

    pub fn check(&self, id: &str) -> Said {
        self.lyracord(id, ["plugin", "check"])
    }

    /// Builds, which has to work, and checks.
    pub fn build_and_check(&self, id: &str) -> Said {
        let built = self.build(id);
        assert!(built.ok, "{}", built.err);
        self.check(id)
    }
}

/// All projects share one folder, so the SDK is compiled once.
pub fn target() -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join("plugins")
}

pub fn run(command: &mut Command) -> Said {
    let output = command.env("CARGO_TARGET_DIR", target()).output().unwrap();
    Said {
        ok: output.status.success(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

impl Said {
    #[track_caller]
    pub fn refuses(&self, part: &str) {
        assert!(!self.ok, "accepted: {}", self.out);
        assert!(self.err.contains(part), "no {part:?} in: {}", self.err);
    }

    #[track_caller]
    pub fn accepts(&self, parts: &[&str]) {
        assert!(self.ok, "{}\n{}", self.out, self.err);
        let whole = self.whole();
        for part in parts {
            assert!(whole.contains(part), "no {part:?} in: {}", self.out);
        }
    }

    /// The output with the lines whole again that were broken to fit.
    pub fn whole(&self) -> String {
        let mut whole = String::new();
        for line in self.out.lines() {
            match line.strip_prefix("  |") {
                Some(rest) => {
                    whole.push(' ');
                    whole += rest.trim_start();
                }
                None => {
                    whole.push('\n');
                    whole += line;
                }
            }
        }
        whole
    }
}
