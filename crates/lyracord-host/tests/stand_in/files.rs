//! Damaged files, a full disk, and plugins that do not behave.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use lyracord_core::settings::SettingsStore;

use crate::support::Home;

pub fn want(home: &Home, id: &str, wanted: bool) {
    SettingsStore::new(home.path(""))
        .update(|edit| {
            edit.set_wanted(&id.parse().unwrap(), wanted);
            Ok(())
        })
        .unwrap();
}

#[test]
fn settings_take_effect_at_the_start_and_while_the_client_runs() {
    let home = Home::new();
    want(&home, "clear-urls", true);
    want(&home, "silent-typing", true);
    let mut client = home.start();
    client.wait_until(&home, |home| home.plugin("silent-typing").0 == "enabled");
    let (state, reason) = home.plugin("clear-urls");
    assert_eq!(state, "unavailable");
    assert!(reason.contains("message-send"), "{reason}");
    want(&home, "silent-typing", false);
    client.wait_until(&home, |home| home.plugin("silent-typing").0 == "disabled");
}

#[test]
fn settings_that_come_while_others_are_applied_are_not_lost() {
    let home = Home::new();
    let mut client = home.start_with(&[("STAND_IN_BUSY", "1")]);
    client.wait_for("reached applied");
    // From here on the engine is busy, until Lyracord has noticed that.
    want(&home, "silent-typing", true);
    client.wait_for("reached busy");
    client.wait_until(&home, |home| home.plugin("silent-typing").0 == "enabled");
}

#[test]
fn with_two_damaged_settings_files_everything_is_off() {
    let home = Home::new();
    want(&home, "silent-typing", true);
    want(&home, "clear-urls", true);
    let secret = r#"{"schema_version": "the words of a private message""#;
    fs::write(home.path("settings.json"), secret).unwrap();
    // One damaged file: its backup is used.
    let mut client = home.start();
    client.wait_until(&home, |home| home.plugin("silent-typing").0 == "enabled");
    let problem = home.status()["settings"].as_str().unwrap().to_owned();
    assert!(problem.contains("its backup is used"), "{problem}");
    client.end("exit 0");

    fs::write(home.path("settings.backup.json"), secret).unwrap();
    let mut client = home.start();
    client.wait_until(&home, |home| home.status()["settings"].is_string());
    let status = home.status();
    let problem = status["settings"].as_str().unwrap();
    assert!(
        problem.contains("both settings files are damaged"),
        "{problem}"
    );
    for plugin in status["plugins"].as_array().unwrap() {
        assert_eq!(plugin["state"], "disabled");
    }
    client.ask("typing 5", "typing 60");
    client.end("exit 0");
    let log = fs::read_to_string(home.path("logs/lyracord.log")).unwrap();
    assert!(!log.contains("private") && !status.to_string().contains("private"));
    assert_eq!(
        fs::read_to_string(home.path("settings.json")).unwrap(),
        secret,
        "kept"
    );
}

#[test]
fn without_a_marker_nothing_is_hooked() {
    let full = |home: &Home| {
        symlink("/dev/full", home.path("recovery.json.tmp")).unwrap();
    };
    let not_a_file = |home: &Home| fs::create_dir(home.path("recovery.json")).unwrap();
    let no_lock = |home: &Home| fs::create_dir(home.path("running.lock")).unwrap();
    for (name, spoil) in [
        ("a full disk", &full as &dyn Fn(&Home)),
        ("a folder in its place", &not_a_file),
        ("no lock", &no_lock),
    ] {
        let home = Home::new();
        spoil(&home);
        let mut client = home.start();
        client.ask("typing 5", "typing 50");
        client.wait_until(&home, |home| home.site("typing").0 == "off");
        let reason = home.site("typing").1;
        assert!(
            reason.starts_with("the marker for the recovery"),
            "{name}: {reason}"
        );
        assert!(client.end("exit 0").success(), "{name}");
    }
}

#[test]
fn a_disk_that_fills_up_before_the_first_call_turns_the_site_off() {
    let home = Home::new();
    let mut client = home.start();
    // From here on only the first call writes the marker.
    client.wait_for("reached left");
    symlink("/dev/full", home.path("recovery.json.tmp")).unwrap();
    client.ask("typing 5", "typing 50");
    client.wait_until(&home, |home| home.site("typing").0 == "off");
}

#[test]
fn a_folder_that_cannot_be_written_leaves_a_working_client() {
    let home = Home::new();
    fs::set_permissions(home.path(""), fs::Permissions::from_mode(0o500)).unwrap();
    let mut client = home.start();
    client.ask("typing 5", "typing 50");
    assert!(client.end("exit 0").success());
    fs::set_permissions(home.path(""), fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn damaged_files_of_every_kind_are_replaced() {
    let home = Home::new();
    let mut client = home.start();
    client.wait_for("reached reported");
    client.end("exit 0");
    let cache = fs::read_dir(home.path("cache/sites"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|end| end == "json"))
        .expect("the answers are kept");
    for bytes in [&b""[..], b"{", b"\xff\xff", b"[1]"] {
        for path in [
            &cache,
            &home.path("recovery.json"),
            &home.path("status.json"),
        ] {
            fs::write(path, bytes).unwrap();
        }
        let mut client = home.start();
        client.ask("typing 5", "typing 60");
        client.wait_until(&home, |home| home.site("typing").0 == "active");
        client.end("exit 0");
        assert_eq!(home.status()["state"], "ended");
    }
}

#[test]
fn a_plugin_that_hangs_at_the_start_stops_nothing_else() {
    let home = Home::new();
    want(&home, "extra", true);
    let mut client = home.start_with(&[("STAND_IN_PLUGIN", "hang"), ("STAND_IN_HEALTHY_MS", "0")]);
    client.wait_until(&home, |home| {
        home.status()["plugins"].as_array().unwrap().len() == 6
            && home.plugin("extra").0 == "enabling"
            && home.status()["healthy"] == true
    });
    client.ask("typing 5", "typing 60");
    assert!(client.end("exit 0").success());
}

#[test]
fn the_storage_is_saved_before_a_clean_end() {
    // The client ends in the second way, which runs no exit functions.
    for end in ["exit 0", "exit-at-once 0"] {
        let home = Home::new();
        want(&home, "extra", true);
        let mut client = home.start_with(&[("STAND_IN_PLUGIN", "store")]);
        client.wait_for("reached applied");
        assert!(client.end(end).success());
        let saved = fs::read_dir(home.path("storage")).unwrap().any(|entry| {
            let size = entry.unwrap().metadata().unwrap().len();
            size >= 900_000
        });
        let log = fs::read_to_string(home.path("logs/lyracord.log")).unwrap();
        assert!(saved, "{end}: {log}");
        assert_eq!(home.status()["state"], "ended", "{end}");
        assert!(home.marker().run().unwrap().end().is_some(), "{end}");
    }
}

#[test]
fn an_end_waits_for_no_plugin_and_keeps_its_code() {
    let home = Home::new();
    want(&home, "extra", true);
    for (end, code) in [("exit 3", 3), ("exit-at-once 4", 4)] {
        let mut client = home.start_with(&[("STAND_IN_PLUGIN", "hang")]);
        client.wait_until(&home, |home| home.plugin("extra").0 == "enabling");
        assert_eq!(client.end(end).code(), Some(code));
        assert_eq!(home.status()["state"], "ended", "{end}");
    }
}

#[test]
fn third_party_plugins_are_unavailable_with_a_reason() {
    for (variables, expected) in [
        (
            &[][..],
            "the compile helper is missing from the installation",
        ),
        (
            &[("STAND_IN_NO_CHILDREN", "1")][..],
            "Discord ignores how child processes end",
        ),
    ] {
        let home = Home::new();
        fs::create_dir_all(home.path("plugins/example")).unwrap();
        let mut client = home.start_with(variables);
        client.wait_until(&home, |home| home.status()["third_party"].is_string());
        let reason = home.status()["third_party"].as_str().unwrap().to_owned();
        assert!(reason.starts_with(expected), "{reason}");
        client.wait_until(&home, |home| home.plugin("clear-urls").0 == "disabled");
        client.ask("typing 5", "typing 60");
    }
}
