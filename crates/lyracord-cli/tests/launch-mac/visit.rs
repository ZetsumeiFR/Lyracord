//! A visit as `scripts/qa/mac-visit.ts` runs it, rehearsed with the stand-in: a temporary folder takes the place of the
//! user's home, and the visit lies in it where it lies in the real one.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use lyracord_core::copy::{CopyRecord, PROGRAM};
use lyracord_guard::BACKGROUND;
use lyracord_macos::running;
use serde_json::Value;

use crate::support::succeed;
use crate::{Installation, change_guard};

/// Far longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(60);

struct Visit {
    installed: Installation,
    home: PathBuf,
    scripts: PathBuf,
}

impl Visit {
    fn new() -> Self {
        let installed = Installation::at("home/lyracord-qa/visit");
        let home = installed.home.ancestors().nth(2).unwrap().to_owned();
        for folder in [
            "Preferences",
            "Keychains",
            "LaunchAgents",
            "Other",
            "Application Support/discord",
        ] {
            let folder = home.join("Library").join(folder);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join("file"), "").unwrap();
        }
        for file in [
            "Preferences/dev.lyracord.phoenix.plist",
            "Keychains/login.keychain-db",
        ] {
            fs::write(home.join("Library").join(file), "").unwrap();
        }
        let scripts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/qa");
        Self {
            installed,
            home,
            scripts,
        }
    }

    /// With this program in the place of `lsof`.
    fn looking_with(lsof: &str) -> Self {
        let mut visit = Self::new();
        let scripts = visit.home.join("scripts");
        fs::create_dir(&scripts).unwrap();
        for entry in fs::read_dir(&visit.scripts).unwrap() {
            let entry = entry.unwrap();
            let bytes = fs::read(entry.path()).unwrap();
            let bytes = match String::from_utf8(bytes) {
                Ok(text) => text.replace("/usr/sbin/lsof", lsof).into_bytes(),
                Err(other) => other.into_bytes(),
            };
            fs::write(scripts.join(entry.file_name()), bytes).unwrap();
        }
        visit.scripts = scripts;
        visit
    }

    fn start(&self, arguments: &[&str]) -> Child {
        Command::new("bun")
            .arg(self.scripts.join("mac-visit.ts"))
            .args(arguments)
            .env("HOME", &self.home)
            .env(BACKGROUND, "1")
            .env(
                "LYRACORD_QA_CLIENT",
                self.installed.home.join("Standin.app"),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap()
    }

    /// The exit code and what was said. The command has a group of its own, which is ended with it, as the runner
    /// does on a Mac.
    fn run(&self, arguments: &[&str]) -> (Option<i32>, String) {
        let child = self.start(arguments);
        let group = format!("-{}", child.id());
        let output = child.wait_with_output().unwrap();
        // Nothing may be left in it.
        let left = Command::new("/bin/kill")
            .args(["-9", "--", &group])
            .output();
        assert!(
            !left.unwrap().status.success(),
            "something stayed in the group"
        );
        let said = [output.stdout, output.stderr].concat();
        (output.status.code(), String::from_utf8(said).unwrap())
    }

    /// The value that the user's word stands for.
    fn plan(&self, step: &[&str]) -> String {
        let (code, said) = self.run(&[&["plan"], step].concat());
        assert_eq!(code, Some(0), "{said}");
        said.split_whitespace().last().unwrap().to_owned()
    }

    fn go(&self, value: &str, step: &[&str]) -> (Option<i32>, String) {
        self.run(&[&step[..1], &["--go-ahead", value], &step[1..]].concat())
    }

    /// A step as it is done when the user has agreed.
    fn step(&self, step: &[&str]) -> (Option<i32>, String) {
        self.go(&self.plan(step), step)
    }

    fn clients(&self) -> Vec<u32> {
        running(&self.installed.app().join(PROGRAM))
    }

    fn can_be_started(&self) -> bool {
        let program = fs::metadata(self.installed.app().join(PROGRAM)).unwrap();
        program.permissions().mode() & 0o111 != 0
    }

    fn file(&self, name: &str) -> Option<Value> {
        serde_json::from_slice(&fs::read(self.installed.home.join(name)).ok()?).ok()
    }

    /// Until the watcher says so.
    fn wait_until(&self, fits: impl Fn(&Value) -> bool) -> Value {
        let started = Instant::now();
        loop {
            let watch = self.file("visit-watch.json").unwrap_or_default();
            if fits(&watch) {
                return watch;
            }
            assert!(started.elapsed() < PATIENCE, "{watch}");
            std::thread::yield_now();
        }
    }

    fn wait_for_the_end(&self) {
        let started = Instant::now();
        while !self.clients().is_empty() {
            assert!(started.elapsed() < PATIENCE, "the copy still runs");
            std::thread::yield_now();
        }
    }

    fn wait_for_the_lock(&self) {
        let started = Instant::now();
        while self.can_be_started() {
            assert!(started.elapsed() < PATIENCE, "the copy can be started");
            std::thread::yield_now();
        }
    }

    /// Ends one of the two that watch, in a way that it cannot notice.
    fn kill(&self, record: &str) {
        let pid = self.file(record).unwrap()["pid"].to_string();
        succeed(Command::new("/bin/kill").args(["-9", &pid]));
    }
}

impl Drop for Visit {
    fn drop(&mut self) {
        // Ends the watcher too.
        let _ = self.run(&["stop"]);
    }
}

#[test]
fn a_step_needs_a_value_of_its_own() {
    let visit = Visit::new();
    for step in ["launch", "dock", "handover", "resign"] {
        for value in [&[][..], &["--go-ahead"], &["--go-ahead", "yes"]] {
            let (code, said) = visit.run(&[&[step], value].concat());
            assert_eq!(code, Some(3), "{step}: {said}");
            assert!(said.contains("go-ahead"), "{said}");
        }
    }
    let start = ["launch", "--", "app", "stay"];
    let value = visit.plan(&start);
    for other in [
        &["launch", "--vanilla", "--", "app", "stay"][..],
        &["launch"],
        &["dock"],
        &["resign"],
    ] {
        let (code, said) = visit.go(&value, other);
        assert_eq!(code, Some(3), "{other:?}: {said}");
    }
    let library = visit.installed.library();
    let bytes = fs::read(&library).unwrap();
    fs::write(&library, [&bytes[..], b"x"].concat()).unwrap();
    assert_eq!(visit.go(&value, &start).0, Some(3), "another library");
    fs::write(&library, bytes).unwrap();
    assert!(visit.clients().is_empty());

    let (code, said) = visit.go(&value, &start);
    assert_eq!(code, Some(0), "{said}");
    assert_eq!(visit.run(&["stop"]).0, Some(0), "always works");
    let (code, said) = visit.go(&value, &start);
    assert_eq!(code, Some(3), "{said}");
    assert!(
        !said.contains("used before"),
        "the copy is a part of it: {said}"
    );
    let value = visit.plan(&start);
    assert_eq!(visit.go(&value, &start).0, Some(0));
    assert_eq!(visit.run(&["stop"]).0, Some(0));
    let (code, said) = visit.go(&value, &start);
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("used before"), "{said}");

    let value = visit.plan(&start);
    let resource = visit.installed.app().join("Contents/Resources/version");
    fs::write(resource, "x").unwrap();
    assert_eq!(visit.go(&value, &start).0, Some(3), "another copy");
}

#[test]
fn the_copy_and_its_watcher_outlive_the_command_that_started_them() {
    let visit = Visit::new();
    assert_eq!(visit.run(&["before"]).0, Some(0));
    let (code, said) = visit.step(&["launch", "--", "data", "helper", "app", "stay"]);
    assert_eq!(code, Some(0), "{said}");
    let client = visit.clients();
    assert_eq!(client.len(), 1, "{said}");
    let (code, said) = visit.step(&["launch"]);
    assert_eq!(code, Some(3), "{said}");

    let looks = visit.wait_until(|_| true)["looks"].as_u64().unwrap();
    visit.wait_until(|watch| watch["looks"].as_u64() > Some(looks + 2));
    let (code, said) = visit.run(&["status"]);
    assert_eq!(code, Some(0), "{said}");
    for line in [
        "the copy: runs",
        "Standin Helper: runs",
        "the watcher: running",
        "sites in status.json: 8",
    ] {
        assert!(said.contains(line), "{line}: {said}");
    }

    // The stand-in ends at once without a step to take, as a client does that hands over.
    let (code, said) = visit.step(&["handover"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(
        said.contains("the same copy runs: yes; the start was handed over"),
        "{said}"
    );
    assert_eq!(visit.clients(), client);

    let (code, said) = visit.run(&["stop"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(visit.clients().is_empty());
    assert!(!visit.can_be_started());
    let (code, said) = visit.run(&["status"]);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains("launcher ended with 143"), "{said}");
    assert_eq!(visit.run(&["after"]).1.trim(), "nothing is new");
    assert!(!visit.installed.home.join("visit-before.json").exists());
}

#[test]
fn an_expected_file_goes_on_and_any_other_ends_the_copy() {
    let visit = Visit::new();
    let library = visit.home.join("Library");
    let path = |name: &str| library.join(name).to_str().unwrap().to_owned();
    let home = visit.home.to_str().unwrap();
    let expected = [
        path("Preferences/dev.lyracord.phoenix.plist"),
        path("Keychains/login.keychain-db"),
    ];
    let (code, said) = visit.step(&[
        "launch",
        "--vanilla",
        "--",
        "open",
        home,
        "open",
        &expected[0],
        "open",
        &expected[1],
        "app",
        "stay",
    ]);
    assert_eq!(code, Some(0), "{said}");
    visit.wait_until(|watch| watch["looks"].as_u64() > Some(3));
    assert_eq!(visit.clients().len(), 1);
    assert_eq!(visit.run(&["stop"]).0, Some(0));

    for (name, reason) in [
        (
            "Other/file",
            "an unexpected file of the home is open in the copy: ~/Library/Other/file",
        ),
        (
            "Application Support/discord/file",
            "a file of the regular Discord is open in the copy",
        ),
    ] {
        // Whether the command still sees it run depends on which is faster.
        visit.step(&[
            "launch",
            "--",
            "helper",
            "open",
            home,
            "open",
            &path(name),
            "app",
            "stay",
        ]);
        let watch = visit.wait_until(|watch| watch["state"] == "stopped");
        assert!(
            watch["reason"].as_str().unwrap().starts_with(reason),
            "{watch}"
        );
        assert!(visit.clients().is_empty());
        assert!(!visit.can_be_started());
        let (code, said) = visit.run(&["status"]);
        assert_eq!(code, Some(1), "{said}");
        assert!(said.contains(reason), "{said}");
    }
}

#[test]
fn a_sign_of_a_missing_separation_ends_the_copy() {
    let visit = Visit::new();
    let (code, said) = visit.step(&["launch", "--", "app", "stay"]);
    assert_eq!(code, Some(0), "{said}");
    fs::write(visit.home.join("Library/LaunchAgents/new.plist"), "").unwrap();
    let stopped = |reason: &str| {
        let watch = visit.wait_until(|watch| watch["state"] == "stopped");
        assert_eq!(watch["reason"], reason);
        assert!(visit.clients().is_empty());
    };
    stopped("/Applications or the login items changed");

    visit.step(&["launch", "--", "foreign", "app", "stay"]);
    stopped("the copy started a program from outside its folder");

    let logs = visit.installed.home.join("discord/logs");
    fs::create_dir_all(&logs).unwrap();
    let line = r#"{"message":"updater: staged"}"#;
    fs::write(logs.join("discord-desktop.log"), line).unwrap();
    visit.step(&["launch", "--", "app", "stay"]);
    stopped("an updater is at work");
    // It was there before the start, so nothing was started at all.
    assert!(!visit.installed.home.join("visit-launch.log").exists());
}

#[test]
fn a_watcher_that_cannot_look_ends_the_copy() {
    let hangs = tempfile::NamedTempFile::new().unwrap();
    fs::write(&hangs, "#!/bin/sh\nexec /bin/sleep 600\n").unwrap();
    fs::set_permissions(hangs.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let hangs = hangs.into_temp_path();
    for lsof in ["/usr/bin/false", hangs.to_str().unwrap()] {
        let visit = Visit::looking_with(lsof);
        visit.step(&["launch", "--", "app", "stay"]);
        let watch = visit.wait_until(|watch| watch["state"] == "stopped");
        let reason = "the open files of the copy cannot be seen";
        assert_eq!(watch["reason"], reason, "{lsof}");
        assert!(visit.clients().is_empty());
    }
}

#[test]
fn when_either_of_those_who_watch_dies_the_copy_ends() {
    let visit = Visit::new();
    for record in ["visit-watch.json", "watchdog.json"] {
        let (code, said) = visit.step(&["launch", "--", "helper", "app", "stay"]);
        assert_eq!(code, Some(0), "{said}");
        visit.kill(record);
        visit.wait_for_the_end();
        visit.wait_for_the_lock();
        let (code, said) = visit.run(&["status"]);
        assert_eq!(code, Some(1), "{said}");
        assert!(
            said.contains("WATCHER DIED") || said.contains("the watchdog ended"),
            "{said}"
        );
    }
}

#[test]
fn a_watcher_that_stands_still_ends_the_copy() {
    let visit = Visit::new();
    assert_eq!(visit.step(&["launch", "--", "app", "stay"]).0, Some(0));
    let pid = visit.file("visit-watch.json").unwrap()["pid"].to_string();
    succeed(Command::new("/bin/kill").args(["-STOP", &pid]));
    visit.wait_for_the_end();
    visit.wait_for_the_lock();
    // It is not left behind either, and the next start is possible.
    let (code, said) = visit.run(&["status"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("WATCHER DIED"), "{said}");
    assert_eq!(visit.run(&["stop"]).0, Some(0));
    assert_eq!(visit.step(&["launch", "--", "app", "stay"]).0, Some(0));
}

#[test]
fn a_copy_that_nobody_watches_is_told_and_can_be_stopped() {
    let visit = Visit::new();
    assert_eq!(visit.step(&["launch", "--", "app", "stay"]).0, Some(0));
    // Both at once: each would end the copy when it sees that the other is gone.
    let pid = |record| visit.file(record).unwrap()["pid"].to_string();
    let both = [pid("watchdog.json"), pid("visit-watch.json")];
    succeed(Command::new("/bin/kill").arg("-9").args(both));
    assert_eq!(visit.clients().len(), 1);
    let (code, said) = visit.run(&["status"]);
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("NOBODY WATCHES THE COPY"), "{said}");
    assert_eq!(visit.run(&["stop"]).0, Some(0));
    assert!(visit.clients().is_empty());
}

#[test]
fn a_start_that_failed_does_not_hold_up_the_next() {
    let visit = Visit::new();
    let started = Instant::now();
    let (code, said) = visit.step(&["launch", "--", "quick"]);
    // Far below the minutes that it waits for a start.
    assert!(started.elapsed() < PATIENCE, "{said}");
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("Discord was not started"), "{said}");
    let (code, said) = visit.step(&["launch", "--", "app", "stay"]);
    assert_eq!(code, Some(0), "{said}");
}

/// What a click does, without coming to the front. Only for a copy that can be started: macOS could show a window about
/// another one.
fn click(visit: &Visit) {
    assert!(visit.can_be_started());
    succeed(
        Command::new("/usr/bin/open")
            .env(BACKGROUND, "1")
            .args(["-g", "-n"])
            .arg(visit.installed.app())
            .args(["--args", "app", "stay"]),
    );
}

#[test]
fn a_click_in_the_dock_starts_only_a_copy_that_is_watched() {
    let visit = Visit::new();
    assert_eq!(visit.step(&["launch", "--", "app", "stay"]).0, Some(0));
    let client = visit.clients()[0].to_string();
    succeed(Command::new("/bin/kill").arg(client));
    visit.wait_for_the_lock();

    let value = visit.plan(&["dock"]);
    let command = visit.start(&["dock", "--go-ahead", &value]);
    visit.wait_until(|watch| watch["state"] == "waiting" && visit.can_be_started());
    click(&visit);
    let output = command.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let (code, said) = visit.run(&["status"]);
    assert_eq!(code, Some(0), "{said}");

    // And without a click `stop` ends the waiting.
    assert_eq!(visit.run(&["stop"]).0, Some(0));
    let value = visit.plan(&["dock"]);
    let command = visit.start(&["dock", "--go-ahead", &value]);
    visit.wait_until(|watch| watch["state"] == "waiting" && visit.can_be_started());
    assert_eq!(visit.run(&["stop"]).0, Some(0));
    assert_eq!(command.wait_with_output().unwrap().status.code(), Some(1));
    assert!(!visit.can_be_started());
}

#[test]
fn another_signature_is_made_only_while_nothing_runs() {
    let visit = Visit::new();
    let record = || CopyRecord::read(&visit.installed.home.join("client")).unwrap();
    assert_eq!(visit.step(&["launch", "--", "app", "stay"]).0, Some(0));
    let before = record();
    assert_eq!(visit.step(&["resign"]).0, Some(3));
    assert_eq!(visit.run(&["stop"]).0, Some(0));
    assert_eq!(visit.step(&["resign"]).0, Some(0));
    assert_eq!(visit.step(&["launch", "--", "app", "stay"]).0, Some(0));
    assert_ne!(record().guard, before.guard);
    // A change that nobody agreed to is noticed.
    assert_eq!(visit.run(&["stop"]).0, Some(0));
    let value = visit.plan(&["launch"]);
    change_guard(&visit.installed);
    assert_eq!(visit.go(&value, &["launch"]).0, Some(3));
}
