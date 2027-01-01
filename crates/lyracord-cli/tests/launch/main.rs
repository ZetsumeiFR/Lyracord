//! `lyracord launch` with the stand-in client and library of `lyracord-host`, in a temporary installation.

#![cfg(target_os = "linux")]

mod alone;
#[path = "../../../lyracord-secrets/tests/support/mod.rs"]
mod keyring;
mod library;
mod several;
mod sign_in;
#[allow(dead_code, reason = "shared with the tests of lyracord-host")]
#[path = "../../../lyracord-host/tests/stand_in/support.rs"]
mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lyracord_core::recovery::Reason;
use support::{Client, Home, copy_program};

const LYRACORD: &str = env!("CARGO_BIN_EXE_lyracord");

/// Builds the stand-ins into the folder these tests were built into.
fn stand_ins() {
    static BUILT: OnceLock<()> = OnceLock::new();
    BUILT.get_or_init(|| {
        let folder = Path::new(LYRACORD).parent().unwrap();
        let mut cargo = Command::new(env!("CARGO"));
        cargo
            .args([
                "build",
                "--quiet",
                "--package",
                "lyracord-host",
                "--examples",
                "--target-dir",
            ])
            .arg(folder.parent().unwrap())
            .current_dir(env!("CARGO_MANIFEST_DIR"));
        if folder.ends_with("release") {
            cargo.arg("--release");
        }
        assert!(cargo.status().unwrap().success());
    });
}

struct Installation {
    home: Home,
}

impl Installation {
    fn new() -> Self {
        stand_ins();
        let home = Home::new();
        for folder in ["bin", "lib", "user", "runtime"] {
            fs::create_dir(home.path(folder)).unwrap();
        }
        copy_program(Path::new(LYRACORD), &home.path("bin/lyracord"));
        fs::copy(support::library(), home.path("lib/liblyracord.so")).unwrap();
        Self { home }
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(self.home.path("bin/lyracord"));
        command
            .arg("launch")
            .args(arguments)
            .env("LYRACORD_HOME", self.home.path(""))
            .env("HOME", self.home.path("user"))
            // No notification of a test reaches a real desktop.
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
            .env("XDG_RUNTIME_DIR", self.home.path("runtime"))
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env_remove("LD_PRELOAD");
        command
    }

    fn launch(&self, arguments: &[&str]) -> Client {
        Client::start(self.command(arguments))
    }

    fn launch_with(&self, name: &str, value: &str) -> Client {
        let mut command = self.command(&[]);
        command.env(name, value);
        Client::start(command)
    }

    /// Ends a client that must not have started, and returns what the command said.
    fn refused(&self) -> String {
        let mut client = self.launch(&[]);
        assert_eq!(client.wait().code(), Some(125));
        let (lines, errors) = client.output();
        assert_eq!(lines, Vec::<String>::new(), "nothing was started");
        // The tests have no desktop; that it was asked is what counts.
        assert!(
            errors.contains("the desktop shows no notification"),
            "{errors}"
        );
        errors
    }

    fn recovery(&self) -> Option<Reason> {
        self.home.marker().recovery()
    }
}

#[test]
fn the_client_gets_lyracord_and_its_files_stay_as_they_are() {
    let installed = Installation::new();
    let before = installed.home.tree("phoenix");
    let mut client = installed.launch(&["discord://-/channels/1", "--", "--flag"]);
    client.ask("typing 5", "typing 60");
    let library = installed.home.path("lib/liblyracord.so");
    client.ask("preload", &format!("preload {}", library.display()));
    client.ask(
        "arguments",
        r#"arguments ["discord://-/channels/1", "--flag"]"#,
    );
    let data = installed.home.path("discord");
    client.ask("data", &format!("data {}", data.display()));
    assert_eq!(
        client.end("exit 7").code(),
        Some(7),
        "the client's own code"
    );
    // Only that it looks at the new build, and that once.
    let (_, errors) = client.output();
    assert_eq!(errors.matches("Lyracord").count(), 1, "{errors}");
    assert_eq!(installed.home.tree("phoenix"), before);
    assert!(installed.home.path("cache/sites/searched").exists());
    let mut client = installed.launch(&[]);
    client.ask("typing 5", "typing 60");
    client.end("exit 0");
    let (_, errors) = client.output();
    assert!(!errors.contains("Lyracord"), "{errors}");
}

#[test]
fn vanilla_starts_the_same_client_without_lyracord() {
    let installed = Installation::new();
    let mut client = installed.launch(&["--vanilla"]);
    client.ask("typing 5", "typing 50");
    client.ask("library", "library false");
    let data = installed.home.path("discord");
    client.ask("data", &format!("data {}", data.display()));
    assert_eq!(client.end("crash").code(), Some(139));
    assert!(!installed.home.path("recovery.json").exists());
}

#[test]
fn a_request_to_end_reaches_a_healthy_client_and_is_no_crash() {
    let installed = Installation::new();
    for _ in 0..3 {
        let mut client = installed.launch_with("STAND_IN_HEALTHY_MS", "0");
        client.wait_for("reached healthy");
        let kill = Command::new("kill").arg(client.pid().to_string()).status();
        assert!(kill.unwrap().success());
        assert_eq!(client.wait().code(), Some(128 + 15));
    }
    let mut client = installed.launch(&[]);
    client.ask("typing 5", "typing 60");
}

#[test]
fn damaged_settings_are_told() {
    let installed = Installation::new();
    for name in ["settings.json", "settings.backup.json"] {
        fs::write(installed.home.path(name), "{").unwrap();
    }
    let mut client = installed.launch(&[]);
    client.ask("typing 5", "typing 60");
    client.end("exit 0");
    let (_, errors) = client.output();
    assert!(
        errors.contains("both settings files are damaged"),
        "{errors}"
    );
}

#[test]
fn what_stands_in_the_way_is_said_plainly() {
    let installed = Installation::new();
    let regular = installed.home.path("user/.config/discord");
    fs::create_dir_all(&regular).unwrap();
    let told = installed.refused();
    assert!(told.contains("a regular Discord has its data in"), "{told}");
    fs::remove_dir(&regular).unwrap();

    set_age(&installed, 15);
    let told = installed.refused();
    assert!(told.contains("2.0.1 was published 15 days ago"), "{told}");
    set_age(&installed, 13);
    let mut client = installed.launch(&[]);
    client.wait_for("main");
    client.end("exit 0");
    assert!(client.output().1.contains("expires within a day"));

    fs::remove_dir_all(installed.home.path("phoenix")).unwrap();
    let told = installed.refused();
    assert!(
        told.contains("there is no complete Discord build"),
        "{told}"
    );
}

/// Dates the stored build.
fn set_age(installed: &Installation, days: u64) {
    let path: PathBuf = installed.home.path("phoenix/linux-x64/2.0.1/build.json");
    let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let published = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60 + 60);
    record["published_at"] = published
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        .into();
    fs::write(path, record.to_string()).unwrap();
}
