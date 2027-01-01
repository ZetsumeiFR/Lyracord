//! `lyracord launch` on macOS, with the library as it is shipped and a stand-in for Discord's client, started by macOS
//! without coming to the front. No notice appears, and no keychain is used.

#![cfg(target_os = "macos")]

#[path = "../../../lyracord-macos/tests/mac/support.rs"]
mod support;
mod visit;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use lyracord_core::copy::{CopyRecord, PROGRAM};
use lyracord_core::recovery::{Reason, RecoveryFile, State};
use lyracord_guard::{BACKGROUND, PREFIX, QA_REFUSE};
use lyracord_macos::running;
use serde_json::{Value, json};
use support::{REGISTER, built, stand_in, succeed};

const LYRACORD: &str = env!("CARGO_BIN_EXE_lyracord");

/// The library as it is shipped, built beside the program of these tests.
fn library() -> &'static Path {
    static LIBRARY: OnceLock<PathBuf> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        let folder = Path::new(LYRACORD).parent().unwrap();
        succeed(
            Command::new(env!("CARGO"))
                .args([
                    "build",
                    "--quiet",
                    "--package",
                    "lyracord-loader",
                    "--target-dir",
                ])
                .arg(folder.parent().unwrap())
                .current_dir(env!("CARGO_MANIFEST_DIR")),
        );
        folder.join("liblyracord.dylib")
    })
}

struct Installation {
    folder: tempfile::TempDir,
    home: PathBuf,
}

impl Installation {
    fn new() -> Self {
        Self::at("Lyracord home")
    }

    /// In this folder of a temporary one.
    fn at(place: &str) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(folder.path()).unwrap().join(place);
        let installed = Self { folder, home };
        for name in ["bin", "lib", "phoenix/osx-arm64/2.0.1/files"] {
            fs::create_dir_all(installed.home.join(name)).unwrap();
        }
        let build = installed.home.join("phoenix/osx-arm64/2.0.1");
        // What the store keeps is not started here. The stand-in takes its place, under a name of its own.
        let program = build.join("files/Discord.app/Contents/MacOS/Discord");
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(&program, "no program").unwrap();
        fs::write(build.join("files/other"), "other").unwrap();
        stand_in(&installed.home, "2.0.1");
        let record = json!({
            "schema_version": 2,
            "version": [2, 0, 1],
            "package_sha256": format!("{:064x}", 1),
            "published_at": null,
            "sequence": 1,
            "contents": [
                { "path": "files/Discord.app/Contents/MacOS/Discord", "size": 10 },
                { "path": "files/other", "size": 5 },
            ],
        });
        fs::write(build.join("build.json"), record.to_string()).unwrap();
        fs::copy(LYRACORD, installed.home.join("bin/lyracord")).unwrap();
        fs::copy(library(), installed.library()).unwrap();
        fs::copy(
            &built().guard,
            installed.home.join("lib/liblyracordguard.dylib"),
        )
        .unwrap();
        installed
    }

    fn library(&self) -> PathBuf {
        self.home.join("lib/liblyracord.dylib")
    }

    fn app(&self) -> PathBuf {
        self.home.join("client/Lyracord Phoenix.app")
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(self.home.join("bin/lyracord"));
        command
            .arg("launch")
            .args(arguments)
            .env("LYRACORD_HOME", &self.home)
            .env(BACKGROUND, "1")
            .env("LYRACORD_QA_CLIENT", self.home.join("Standin.app"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// The exit code, and what the command said.
    fn launch(&self, arguments: &[&str]) -> (Option<i32>, String) {
        told(&self.command(arguments).output().unwrap())
    }

    fn state(&self) -> State {
        RecoveryFile::new(&self.home).load().unwrap()
    }

    fn status(&self) -> Option<Value> {
        let status = fs::read(self.home.join("status.json")).ok()?;
        serde_json::from_slice(&status).ok()
    }
}

impl Drop for Installation {
    fn drop(&mut self) {
        // Only after a failure is one left.
        for client in running(&self.app().join(PROGRAM)) {
            let _ = Command::new("/bin/kill").arg(client.to_string()).output();
        }
        // It may never have been started.
        let _ = Command::new(REGISTER).arg("-u").arg(self.app()).output();
        let _ = self.folder.path();
    }
}

/// The text of the window.
fn notice(errors: &str) -> &str {
    let mut lines = errors.lines();
    let notice = lines.find_map(|line| line.strip_prefix("notice: Discord was not started. "));
    notice.unwrap_or_else(|| panic!("no notice: {errors}"))
}

fn told(output: &Output) -> (Option<i32>, String) {
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.code(), errors)
}

/// Waits until the launcher has written down which client it started.
fn started(installed: &Installation, launcher: &mut Child) -> u32 {
    let path = installed.home.join("launch.lock");
    // Bounded by the launcher: it ends when the client does, and no client here stays without being told to.
    loop {
        let text = fs::read_to_string(&path).unwrap_or_default();
        if let Some(pid) = text.split(' ').next().and_then(|pid| pid.parse().ok()) {
            return pid;
        }
        assert!(
            launcher.try_wait().unwrap().is_none(),
            "the launcher has ended"
        );
        std::thread::yield_now();
    }
}

#[test]
fn the_copy_gets_lyracord_and_the_launcher_its_exit_code() {
    let installed = Installation::new();
    let (code, errors) = installed.launch(&["--", "app", "3"]);
    assert_eq!(code, Some(3), "{errors}");
    assert_eq!(
        fs::read_link(installed.home.join("client/library")).unwrap(),
        installed.library()
    );
    let status = installed.status().expect("the library wrote it");
    assert_eq!(status["sites"].as_array().unwrap().len(), 8, "{status}");
    assert!(installed.state().recovery().is_none());

    let (code, errors) = installed.launch(&["--", "app", "0"]);
    assert_eq!(code, Some(0), "{errors}");
}

#[test]
fn a_first_start_that_ends_at_once_is_told() {
    let installed = Installation::new();
    // Ends before macOS knows it as an application.
    let (code, errors) = installed.launch(&["--", "quick"]);
    assert_eq!(code, Some(125), "{errors}");
    assert!(notice(&errors).contains("it ended at once"), "{errors}");
}

#[test]
fn vanilla_starts_the_same_copy_without_lyracord() {
    let installed = Installation::new();
    let (code, errors) = installed.launch(&["--vanilla", "--", "app", "4"]);
    assert_eq!(code, Some(4), "{errors}");
    assert!(installed.app().is_dir());
    assert!(!installed.home.join("client/library").is_symlink());
    assert!(installed.status().is_none());
    assert!(!installed.home.join("recovery.json").exists());
}

#[test]
fn two_starts_that_are_killed_lead_to_a_recovery_without_the_library() {
    let installed = Installation::new();
    for _ in 0..2 {
        let (code, errors) = installed.launch(&["--", "app", "signal9"]);
        assert_eq!(code, Some(128 + 9), "{errors}");
    }
    let (code, errors) = installed.launch(&["--", "app", "0"]);
    assert_eq!(code, Some(0), "{errors}");
    assert!(errors.contains("Lyracord is off"), "{errors}");
    assert!(!installed.home.join("client/library").is_symlink());
    assert!(
        matches!(installed.state().recovery(), Some(Reason::FailedStarts)),
        "{:?}",
        installed.state()
    );
    let (code, _) = installed.launch(&["--normal", "--", "app", "0"]);
    assert_eq!(code, Some(0));
    assert!(installed.home.join("client/library").is_symlink());
}

#[test]
fn a_request_to_end_reaches_the_client() {
    let installed = Installation::new();
    let mut launcher = installed.command(&["--", "app", "stay"]).spawn().unwrap();
    let client = started(&installed, &mut launcher);
    let (code, errors) = installed.launch(&["--vanilla"]);
    assert_eq!(code, Some(125), "one client at a time: {errors}");
    assert!(errors.contains("already running"), "{errors}");
    succeed(Command::new("/bin/kill").arg(launcher.id().to_string()));
    let (code, errors) = told(&launcher.wait_with_output().unwrap());
    assert_eq!(code, Some(128 + 15), "{errors}");
    let gone = Command::new("/bin/kill")
        .args(["-0", &client.to_string()])
        .output();
    assert!(!gone.unwrap().status.success());
}

#[test]
fn a_client_that_starts_itself_again_is_followed_and_keeps_lyracord() {
    let installed = Installation::new();
    let (code, errors) = installed.launch(&["--", "app", "again"]);
    assert_eq!(code, Some(5), "the end of the second one: {errors}");
    assert!(installed.status().is_some());
}

#[test]
fn a_changed_copy_is_refused_with_the_words_of_macos() {
    let installed = Installation::new();
    assert_eq!(installed.launch(&["--", "app", "0"]).0, Some(0));
    fs::write(installed.app().join("Contents/Resources/version"), "x").unwrap();
    let (code, errors) = installed.launch(&["--", "app", "0"]);
    assert_eq!(code, Some(125));
    // Without a terminal the window is all there is, so everything is in it.
    let notice = notice(&errors);
    assert!(
        notice.contains("a sealed resource is missing or invalid"),
        "{notice}"
    );
    assert!(
        notice.contains("Quit Discord first, then delete that folder"),
        "{notice}"
    );
}

#[test]
fn a_damaged_library_leaves_the_client_alone() {
    let installed = Installation::new();
    fs::write(installed.library(), "x").unwrap();
    let (code, errors) = installed.launch(&["--", "app", "0"]);
    assert_eq!(code, Some(0), "{errors}");
    assert!(
        errors.contains("Discord starts without Lyracord"),
        "{errors}"
    );
    assert!(!installed.home.join("client/library").is_symlink());
}

#[test]
fn from_the_dock_the_copy_does_what_the_last_launch_decided() {
    let installed = Installation::new();
    let status = installed.home.join("status.json");
    for (mode, has_lyracord) in [("--normal", true), ("--vanilla", false)] {
        let (code, errors) = installed.launch(&[mode, "--", "app", "0"]);
        assert_eq!(code, Some(0), "{errors}");
        let _ = fs::remove_file(&status);
        // What a click does, without coming to the front, and waiting for the end.
        succeed(
            Command::new("/usr/bin/open")
                .env(BACKGROUND, "1")
                .args(["-g", "-n", "-W"])
                .arg(installed.app())
                .args(["--args", "app", "6"]),
        );
        assert_eq!(status.exists(), has_lyracord, "{mode}");
        if has_lyracord {
            // Nobody watched, so the library learned the code from the guard.
            let written = fs::read_to_string(installed.home.join("recovery.json")).unwrap();
            let written: Value = serde_json::from_str(&written).unwrap();
            assert_eq!(written["run"]["end"]["exit"], 6, "{written}");
        }
    }
}

#[test]
fn a_plugin_is_prepared_by_the_helper_beside_the_library() {
    for has_helper in [true, false] {
        let installed = Installation::new();
        let plugin = installed.home.join("plugins/rust-guest");
        fs::create_dir_all(&plugin).unwrap();
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../lyracord-wasm/tests/rust-guest");
        for name in ["plugin.toml", "plugin.wasm"] {
            fs::copy(fixture.join(name), plugin.join(name)).unwrap();
        }
        if has_helper {
            let folder = installed.home.join("libexec");
            fs::create_dir(&folder).unwrap();
            let helper = folder.join("lyracord-wasm-compiler");
            fs::copy(lyracord_wasm::built_helper(), helper).unwrap();
        }
        let status = status_with_plugin(&installed);
        let problem = status["third_party"].as_str().unwrap_or_default();
        let plugins = status["plugins"].as_array().unwrap();
        let found = plugins.iter().find(|plugin| plugin["id"] == "rust-guest");
        // Only what was compiled has a hash. Nobody has agreed to it, so it does not run.
        let is_prepared = found.is_some_and(|found| found["sha256"].is_string());
        assert_eq!(is_prepared, has_helper, "{status}");
        assert_eq!(
            problem.contains("helper is missing"),
            !has_helper,
            "{status}"
        );
    }
}

/// What the library reports once it has looked at the plugin, from a client that ends after that.
fn status_with_plugin(installed: &Installation) -> Value {
    let mut launcher = installed.command(&["--", "app", "stay"]).spawn().unwrap();
    let started = Instant::now();
    let status = loop {
        let status = installed.status().unwrap_or_default();
        let plugins = status["plugins"].as_array().into_iter().flatten();
        let is_known = plugins
            .into_iter()
            .any(|plugin| plugin["id"] == "rust-guest");
        if is_known || started.elapsed() > Duration::from_secs(30) {
            break status;
        }
        assert!(
            launcher.try_wait().unwrap().is_none(),
            "the client has ended"
        );
        std::thread::yield_now();
    };
    succeed(Command::new("/bin/kill").arg(launcher.id().to_string()));
    launcher.wait().unwrap();
    status
}

#[test]
fn a_copy_that_refuses_to_start_tells_the_user_why() {
    let installed = Installation::new();
    let refused = |mode: &[&str]| {
        let mut command = installed.command(&[mode, &["--", "app", "0"]].concat());
        let (code, errors) = told(&command.env(QA_REFUSE, "1").output().unwrap());
        assert_eq!(code, Some(125), "{errors}");
        let notice = notice(&errors).to_owned();
        let reason = "its sign-in cannot be kept apart from that of a regular Discord";
        assert!(notice.contains(reason), "{notice}");
        assert!(notice.contains("A newer Lyracord may help"), "{notice}");
    };
    // The first copy, one that is there already, and one without Lyracord.
    refused(&[]);
    assert!(!installed.app().exists());
    assert_eq!(installed.launch(&["--", "app", "0"]).0, Some(0));
    refused(&[]);
    refused(&["--vanilla"]);
    assert_eq!(installed.launch(&["--", "app", "0"]).0, Some(0));
}

#[test]
fn a_client_from_the_dock_keeps_its_copy() {
    let installed = Installation::new();
    // So the client has no library of Lyracord's whose lock could tell about it.
    assert_eq!(
        installed.launch(&["--vanilla", "--", "app", "0"]).0,
        Some(0)
    );
    succeed(
        Command::new("/usr/bin/open")
            .env(BACKGROUND, "1")
            .args(["-g", "-n"])
            .arg(installed.app())
            .args(["--args", "app", "stay"]),
    );
    let program = installed.app().join(PROGRAM);
    let [client] = running(&program)[..] else {
        panic!("`open` returns when the client runs");
    };
    let folder = installed.home.join("client");
    let before = CopyRecord::read(&folder).unwrap();
    change_guard(&installed);
    let (code, errors) = installed.launch(&["--vanilla"]);
    assert_eq!(code, Some(125), "{errors}");
    assert!(notice(&errors).contains("already running"), "{errors}");
    // Hands over so fast that macOS never knows it as an application.
    let (code, errors) = installed.launch(&["--", "quick"]);
    assert_eq!(code, Some(0), "{errors}");
    assert!(errors.contains("gets this start"), "{errors}");
    assert!(!errors.contains("notice: "), "{errors}");
    let (code, errors) = installed.launch(&["--", "app", "0"]);
    let (still, after) = (running(&program), CopyRecord::read(&folder));
    succeed(Command::new("/bin/kill").arg(client.to_string()));
    assert_eq!(
        code,
        Some(0),
        "the end of the one that hands over: {errors}"
    );
    assert!(errors.contains("gets this start"), "{errors}");
    assert_eq!(still, [client]);
    assert_eq!(after.as_ref(), Some(&before));

    while !running(&program).is_empty() {
        // Bounded by the signal above, which nothing in the client holds back.
        std::thread::yield_now();
    }
    assert_eq!(installed.launch(&["--", "app", "0"]).0, Some(0));
    assert_ne!(CopyRecord::read(&folder).unwrap().guard, before.guard);
}

/// As after an update of Lyracord.
fn change_guard(installed: &Installation) {
    let path = installed.home.join("lib/liblyracordguard.dylib");
    let mut bytes = fs::read(&path).unwrap();
    let prefix = PREFIX.as_bytes();
    let found = bytes.windows(prefix.len()).position(|part| part == prefix);
    let mark = found.unwrap() + prefix.len();
    bytes[mark] = if bytes[mark] == b'0' { b'1' } else { b'0' };
    fs::write(path, bytes).unwrap();
}
