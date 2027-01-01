//! Plugins of other authors in the client: with the real sandbox and the real compile helper.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use lyracord_api::{Permission, PluginId};
use lyracord_core::settings::SettingsStore;
use sha2::{Digest, Sha256};

use crate::files::want;
use crate::support::{Client, Home, copy_program, library};

/// What the sandbox's own tests use. `@...@` are the places for code.
const GUEST: &str = include_str!("../../../lyracord-wasm/tests/guests/plugin.wat");
const PERMISSIONS: [Permission; 2] = [Permission::Typing, Permission::Storage];
const STORE: &str = "i32.const 64 i32.const 6 i32.const 64 i32.const 6 call $set drop";

/// Writes a plugin that runs `code` when it is turned on.
fn add(home: &Home, id: &str, code: &str) {
    let text = format!(
        "api-version = \"1.0.0\"\nid = \"{id}\"\nname = \"Made up\"\nversion = \"0.1.0\"\n\
         permissions = [\"typing\", \"storage\"]\n"
    );
    let bytes: String = text.bytes().map(|one| format!("\\{one:02x}")).collect();
    let mut source = GUEST
        .replace("@MANIFEST@", &bytes)
        .replace("@LENGTH@", &text.len().to_string())
        .replace("@ENABLE@", code);
    for place in [
        "MANIFEST_BODY",
        "DISABLE",
        "CHANGED",
        "MESSAGE",
        "UPLOAD",
        "TYPING",
    ] {
        source = source.replace(&format!("@{place}@"), "");
    }
    let folder = home.path("plugins").join(id);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("plugin.toml"), text).unwrap();
    fs::write(folder.join("plugin.wasm"), wat::parse_str(source).unwrap()).unwrap();
}

fn hash(home: &Home, id: &str) -> [u8; 32] {
    Sha256::digest(fs::read(home.path("plugins").join(id).join("plugin.wasm")).unwrap()).into()
}

/// What `lyracord plugin enable` saves after the question.
fn consent(home: &Home, id: &str) {
    let plugin: PluginId = id.parse().unwrap();
    SettingsStore::new(home.path(""))
        .update(|edit| {
            edit.consent_component(&plugin, hash(home, id), &BTreeSet::from(PERMISSIONS));
            edit.set_wanted(&plugin, true);
            Ok(())
        })
        .unwrap();
}

/// The library and the helper as they are installed.
fn install(home: &Home) -> PathBuf {
    let (lib, libexec) = (home.path("installed/lib"), home.path("installed/libexec"));
    fs::create_dir_all(&lib).unwrap();
    fs::create_dir_all(&libexec).unwrap();
    copy_program(&library(), &lib.join("liblyracord.so"));
    let helper = libexec.join("lyracord-wasm-compiler");
    copy_program(lyracord_wasm::built_helper(), &helper);
    helper
}

fn start(home: &Home) -> Client {
    let library = home.path("installed/lib/liblyracord.so");
    home.start_with(&[("LD_PRELOAD", library.to_str().unwrap())])
}

fn is(home: &Home, id: &str, state: &str) -> bool {
    home.plugin(id).0 == state
}

#[test]
fn a_plugin_runs_only_with_consent_for_its_file() {
    let home = Home::new();
    install(&home);
    for id in ["agreed", "asked", "other-file", "unwanted"] {
        add(&home, id, "");
        consent(&home, id);
    }
    want(&home, "unwanted", false);
    add(&home, "other-file", "nop");
    SettingsStore::new(home.path(""))
        .update(|edit| {
            edit.revoke_permissions(&"asked".parse().unwrap());
            Ok(())
        })
        .unwrap();
    let mut client = start(&home);
    // Never an empty answer before anybody has looked.
    client.wait_for("reached reported");
    let first = home.status();
    let listed = first["plugins"].as_array().unwrap();
    assert!(
        first["third_party"] == "they are still being looked for"
            || listed.iter().any(|one| one["origin"] == "third-party"),
        "{first}"
    );
    client.wait_until(&home, |home| {
        is(home, "agreed", "enabled")
            && is(home, "asked", "unavailable")
            && is(home, "other-file", "unavailable")
            && is(home, "unwanted", "disabled")
    });
    for id in ["asked", "other-file"] {
        let reason = home.plugin(id).1;
        assert!(
            reason.contains(&format!("lyracord plugin enable {id}")),
            "{reason}"
        );
    }
    let status = home.status();
    assert!(status["third_party"].is_null(), "{status}");
    let plugins = status["plugins"].as_array().unwrap();
    let agreed = plugins.iter().find(|one| one["id"] == "agreed").unwrap();
    assert_eq!(agreed["origin"], "third-party");
    assert_eq!(agreed["version"], "0.1.0");
    let hash: String = hash(&home, "agreed")
        .iter()
        .map(|one| format!("{one:02x}"))
        .collect();
    assert_eq!(agreed["sha256"], hash);
    // The hook is there. The stand-in gives the engine no event, so this says nothing about what a
    // plugin gets.
    client.ask("typing 5", "typing 60");
}

#[test]
fn broken_plugins_stop_nothing_else() {
    let home = Home::new();
    install(&home);
    want(&home, "silent-typing", true);
    for (id, code) in [
        ("good", ""),
        ("hangs", "(loop $forever br $forever)"),
        ("crashes", "unreachable"),
        ("invalid", "i64.const 1 i32.const 1 i32.add drop"),
        ("no-manifest", ""),
        ("renamed", ""),
        ("clear-urls", ""),
    ] {
        add(&home, id, code);
        if id != "clear-urls" {
            consent(&home, id);
        }
    }
    fs::write(home.path("plugins/no-manifest/plugin.toml"), "private = [").unwrap();
    fs::rename(
        home.path("plugins/renamed"),
        home.path("plugins/other-name"),
    )
    .unwrap();
    fs::create_dir(home.path("plugins/Bad Name")).unwrap();
    let mut client = start(&home);
    client.wait_until(&home, |home| {
        is(home, "good", "enabled")
            && ["hangs", "crashes", "invalid"]
                .iter()
                .all(|id| is(home, id, "faulted"))
            && is(home, "silent-typing", "enabled")
    });
    for (id, expected) in [
        ("hangs", "ran longer than a plugin may. Turn it off"),
        ("crashes", "crashed. Turn it off"),
        ("invalid", "invalid WebAssembly component"),
        ("no-manifest", "invalid plugin manifest"),
        ("other-name", "does not match the manifest"),
    ] {
        let (_, reason) = home.plugin(id);
        assert!(reason.contains(expected), "{id}: {reason}");
    }
    let status = home.status();
    let of = |id: &str| -> Vec<_> {
        let plugins = status["plugins"].as_array().unwrap();
        let found = plugins.iter().filter(|one| one["id"] == id);
        found
            .map(|one| one["origin"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(of("clear-urls"), ["built-in", "third-party"]);
    let text = status.to_string();
    assert!(
        !text.contains("private") && !text.contains("Bad Name"),
        "{text}"
    );
    client.ask("ui 2", "ui 200");
    assert!(client.end("exit 0").success());

    // What the file itself caused is not prepared again; the folder for that is not a plugin's.
    let mut client = start(&home);
    client.wait_until(&home, |home| is(home, "invalid", "faulted"));
    let reason = home.plugin("invalid").1;
    assert!(reason.contains("failed before"), "{reason}");
}

#[test]
fn without_its_helper_every_plugin_says_why_and_lyracord_works() {
    for damaged in [false, true] {
        let home = Home::new();
        let helper = install(&home);
        add(&home, "agreed", "");
        consent(&home, "agreed");
        want(&home, "silent-typing", true);
        fs::remove_file(&helper).unwrap();
        if damaged {
            fs::write(&helper, "another version").unwrap();
        }
        let mut client = start(&home);
        client.wait_until(&home, |home| {
            is(home, "agreed", "unavailable") && is(home, "silent-typing", "enabled")
        });
        for reason in [
            home.plugin("agreed").1,
            home.status()["third_party"].as_str().unwrap().to_owned(),
        ] {
            assert!(reason.contains("Install Lyracord again"), "{reason}");
        }
        client.ask("typing 5", "typing 60");
    }
}

#[test]
fn a_full_folder_does_not_fill_the_status() {
    for has_helper in [true, false] {
        let home = Home::new();
        let helper = install(&home);
        if !has_helper {
            fs::remove_file(helper).unwrap();
        }
        for number in 0..300 {
            fs::create_dir_all(home.path(&format!("plugins/Not a plugin {number}"))).unwrap();
        }
        fs::create_dir(home.path("plugins/no-files")).unwrap();
        let mut client = start(&home);
        // The one that could be a plugin is always among them.
        client.wait_until(&home, |home| is(home, "no-files", "unavailable"));
        let status = home.status();
        let plugins = status["plugins"].as_array().unwrap();
        let listed = plugins.iter().filter(|one| one["origin"] == "third-party");
        assert_eq!(listed.count(), 20);
        assert_eq!(status["third_party_unlisted"], 281);
    }
}

#[test]
fn a_running_client_follows_changes_except_to_a_loaded_file() {
    let home = Home::new();
    install(&home);
    let mut client = start(&home);
    client.wait_until(&home, |home| {
        home.status()["third_party"] == "none is installed"
    });
    // The first plugin ever, while the client runs.
    add(&home, "late", "");
    consent(&home, "late");
    client.wait_until(&home, |home| is(home, "late", "enabled"));
    want(&home, "late", false);
    client.wait_until(&home, |home| is(home, "late", "disabled"));
    add(&home, "late", "nop");
    consent(&home, "late");
    // The consent is there already; only the loaded file is another one.
    client.wait_until(&home, |home| {
        is(home, "late", "unavailable") && home.plugin("late").1.contains("Restart Discord")
    });
    assert!(!home.plugin("late").1.contains("consent"));
    // Without consent for the new file, that is what is missing.
    SettingsStore::new(home.path(""))
        .update(|edit| {
            edit.revoke_permissions(&"late".parse().unwrap());
            Ok(())
        })
        .unwrap();
    client.wait_until(&home, |home| {
        home.plugin("late")
            .1
            .contains("lyracord plugin enable late")
    });
    consent(&home, "late");
    assert!(client.end("exit 0").success());
    let mut client = start(&home);
    client.wait_until(&home, |home| is(home, "late", "enabled"));
}

#[test]
fn recovery_leaves_all_of_them_out() {
    let home = Home::new();
    install(&home);
    add(&home, "agreed", "");
    consent(&home, "agreed");
    // Recovery ends with a new version, so this one has to be known first.
    let mut client = start(&home);
    client.wait_until(&home, |home| is(home, "agreed", "enabled"));
    client.end("exit 0");
    home.recovery()
        .change(|state| state.ask_for_recovery())
        .unwrap();
    let mut client = start(&home);
    client.wait_for("main");
    let status = home.status();
    assert!(status["recovery"].is_string());
    let reason = status["third_party"].as_str().unwrap();
    assert!(reason.contains("recovery"), "{reason}");
    client.ask("typing 5", "typing 50");
}

#[test]
fn the_storage_of_a_plugin_is_saved_before_a_clean_end() {
    for end in ["exit 0", "exit-at-once 0"] {
        let home = Home::new();
        install(&home);
        add(&home, "keeper", STORE);
        consent(&home, "keeper");
        let mut client = start(&home);
        client.wait_until(&home, |home| is(home, "keeper", "enabled"));
        assert!(client.end(end).success());
        let saved = fs::read_to_string(home.path("storage/keeper")).unwrap();
        assert!(saved.contains("edited"), "{end}: {saved}");
        assert!(home.status()["storage"].is_null());
    }
}
