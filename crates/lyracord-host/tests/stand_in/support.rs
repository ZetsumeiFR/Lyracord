//! A temporary store with the stand-in client in the place of Phoenix, and its processes.

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use lyracord_core::recovery::{End, RecoveryFile, State, boot_id};
use serde_json::{Value, json};
use tempfile::TempDir;

/// Far longer than anything here takes, also on a busy machine.
const PATIENCE: Duration = Duration::from_secs(60);

/// A file that `cargo test` built from `examples`.
fn example(name: &str) -> PathBuf {
    let own = std::env::current_exe().unwrap();
    own.ancestors()
        .map(|folder| folder.join("examples").join(name))
        .find(|path| path.is_file())
        .unwrap_or_else(|| panic!("{name} was not built"))
}

/// Copies a program in a process of its own. The system does not start a program that is open for writing, and
/// a file that this process writes is open for a moment in every child that another test starts meanwhile.
pub fn copy_program(from: &Path, to: &Path) {
    let copied = Command::new("cp").arg(from).arg(to).status().unwrap();
    assert!(copied.success());
}

pub struct Home {
    folder: TempDir,
}

impl Home {
    pub fn new() -> Self {
        let home = Self {
            folder: tempfile::tempdir().unwrap(),
        };
        home.add_build([2, 0, 1], 1);
        home
    }

    /// Everything of Lyracord is here, through `LYRACORD_HOME`.
    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// Puts a build in the store. The one with the highest sequence is the current one.
    pub fn add_build(&self, version: [u32; 3], sequence: u64) {
        let [major, minor, patch] = version;
        let folder = self.path(&format!("phoenix/linux-x64/{major}.{minor}.{patch}"));
        fs::create_dir_all(folder.join("files/bin")).unwrap();
        fs::create_dir_all(folder.join("files/lib")).unwrap();
        let client = example("stand-in-phoenix");
        copy_program(&client, &folder.join("files/bin/discord-phoenix"));
        copy_program(&client, &folder.join("files/lib/helper"));
        let size = fs::metadata(&client).unwrap().len();
        let record = json!({
            "schema_version": 2,
            "version": version,
            "package_sha256": format!("{sequence:064x}"),
            "published_at": null,
            "sequence": sequence,
            "contents": [
                { "path": "files/bin/discord-phoenix", "size": size },
                { "path": "files/lib/helper", "size": size },
            ],
        });
        fs::write(folder.join("build.json"), record.to_string()).unwrap();
    }

    pub fn client(&self) -> PathBuf {
        self.path("phoenix/linux-x64/2.0.1/files/bin/discord-phoenix")
    }

    pub fn start(&self) -> Client {
        self.start_with(&[])
    }

    pub fn start_with(&self, variables: &[(&str, &str)]) -> Client {
        self.start_program(&self.client(), variables)
    }

    pub fn start_program(&self, program: &Path, variables: &[(&str, &str)]) -> Client {
        let mut command = Command::new(program);
        command
            .env("LYRACORD_HOME", self.folder.path())
            .env("LD_PRELOAD", library())
            .envs(variables.iter().copied());
        Client::start(command)
    }

    pub fn status(&self) -> Value {
        serde_json::from_slice(&fs::read(self.path("status.json")).unwrap()).unwrap()
    }

    /// State and reason of a site.
    pub fn site(&self, name: &str) -> (String, String) {
        find(&self.status()["sites"], "site", name)
    }

    pub fn plugin(&self, id: &str) -> (String, String) {
        find(&self.status()["plugins"], "id", id)
    }

    pub fn marker(&self) -> State {
        self.recovery().load().unwrap()
    }

    pub fn recovery(&self) -> RecoveryFile {
        RecoveryFile::new(self.folder.path())
    }

    /// What `lyracord launch` writes down when the client has ended.
    pub fn note_end(&self, client: &Client, status: ExitStatus) {
        use std::os::unix::process::ExitStatusExt;
        let end = status
            .code()
            .map_or_else(|| End::Signal(status.signal().unwrap()), End::Exit);
        self.recovery()
            .change(|state| state.end(client.pid(), end, &boot_id()))
            .unwrap();
    }

    /// Every file and folder below a path, with content, mode and time.
    pub fn tree(&self, name: &str) -> BTreeMap<PathBuf, (u32, i64, i64, Vec<u8>)> {
        let mut found = BTreeMap::new();
        let mut pending = vec![self.path(name)];
        while let Some(path) = pending.pop() {
            let metadata = fs::symlink_metadata(&path).unwrap();
            let content = if metadata.is_dir() {
                let entries = fs::read_dir(&path).unwrap();
                pending.extend(entries.map(|entry| entry.unwrap().path()));
                Vec::new()
            } else {
                fs::read(&path).unwrap()
            };
            let entry = (
                metadata.mode(),
                metadata.mtime(),
                metadata.mtime_nsec(),
                content,
            );
            found.insert(path, entry);
        }
        found
    }
}

/// Empty for what the status does not list yet.
fn find(list: &Value, key: &str, name: &str) -> (String, String) {
    let list = list.as_array().unwrap();
    let Some(entry) = list.iter().find(|entry| entry[key] == name) else {
        return Default::default();
    };
    let text = |key: &str| entry[key].as_str().unwrap_or_default().to_owned();
    (text("state"), text("reason"))
}

pub fn library() -> PathBuf {
    example("libstand_in_loader.so")
}

/// A running stand-in client. It is killed when the test is done with it.
pub struct Client {
    process: Child,
    input: ChildStdin,
    lines: Receiver<String>,
    errors: Option<JoinHandle<String>>,
    seen: Vec<String>,
}

impl Client {
    /// Runs a program and talks to it through its standard streams.
    pub fn start(mut command: Command) -> Self {
        let mut process = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let mut errors = process.stderr.take().unwrap();
        let (send, lines) = channel();
        thread::spawn(move || {
            for line in output.lines() {
                if send.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self {
            input: process.stdin.take().unwrap(),
            process,
            lines,
            errors: Some(thread::spawn(move || {
                let mut text = String::new();
                errors.read_to_string(&mut text).unwrap();
                text
            })),
            seen: Vec::new(),
        }
    }

    pub fn pid(&self) -> u32 {
        self.process.id()
    }

    /// Waits for a line that was not waited for yet, and skips those before it. Lines of different threads come in
    /// any order, so never wait for two of them one after the other; [`wait_until`](Self::wait_until) is for that.
    pub fn wait_for(&mut self, line: &str) {
        assert!(
            self.try_wait_for(line),
            "ended without {line:?} after {:?}",
            self.seen
        );
    }

    /// A program that has ended does not hear it, which the next wait for an answer shows.
    pub fn say(&mut self, command: &str) {
        drop(writeln!(self.input, "{command}"));
    }

    /// As [`wait_for`](Self::wait_for), but false when the program ends without the line.
    pub fn try_wait_for(&mut self, line: &str) -> bool {
        loop {
            match self.lines.recv_timeout(PATIENCE) {
                Ok(seen) => {
                    let is_it = seen == line;
                    self.seen.push(seen);
                    if is_it {
                        return true;
                    }
                }
                Err(RecvTimeoutError::Timeout) => panic!("no {line:?} after {:?}", self.seen),
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
    }

    /// Gives a command and waits for the result.
    pub fn ask(&mut self, command: &str, answer: &str) {
        self.say(command);
        self.wait_for(answer);
    }

    /// Gives a command and returns what follows the first word of the answer.
    #[allow(dead_code, reason = "only the tests of the launcher need it")]
    pub fn learn(&mut self, command: &str, word: &str) -> String {
        self.say(command);
        loop {
            let seen = self.lines.recv_timeout(PATIENCE).unwrap();
            let answer = seen
                .strip_prefix(word)
                .map(|rest| rest.trim_start().to_owned());
            self.seen.push(seen);
            if let Some(answer) = answer {
                return answer;
            }
        }
    }

    /// Waits until a report on disk fits. Each new report is announced, so nothing is polled.
    pub fn wait_until(&mut self, home: &Home, fits: impl Fn(&Home) -> bool) {
        if !self.seen.iter().any(|line| line == "reached reported") {
            self.wait_for("reached reported");
        }
        while !fits(home) {
            self.wait_for("reached reported");
        }
    }

    pub fn kill(&mut self) -> ExitStatus {
        self.process.kill().unwrap();
        self.process.wait().unwrap()
    }

    /// Ends the program with a command.
    pub fn end(&mut self, command: &str) -> ExitStatus {
        self.say(command);
        self.process.wait().unwrap()
    }

    /// Waits for a program that ends by itself.
    pub fn wait(&mut self) -> ExitStatus {
        self.process.wait().unwrap()
    }

    /// Everything the program printed, once it has ended.
    pub fn output(&mut self) -> (Vec<String>, String) {
        let mut lines = std::mem::take(&mut self.seen);
        lines.extend(self.lines.iter());
        let errors = self.errors.take().unwrap().join().unwrap();
        (lines, errors)
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // It may have ended already.
        drop(self.process.kill());
        drop(self.process.wait());
    }
}
