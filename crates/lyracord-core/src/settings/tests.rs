mod damage;
mod interruption;
mod processes;
mod unknown;

#[test]
fn grant_by_id_invalidates_the_component_hash() {
    let mut settings = Settings::default();
    let mut e = SettingsEdit::new(&mut settings);
    e.consent_component(&plugin(), [1; 32], &Default::default());
    e.grant(&plugin(), &[Permission::Storage].into());
    assert_eq!(e.wasm_sha256(&plugin()), None);
}

#[test]
fn revoke_clears_the_hash_even_without_grants() {
    let mut settings = Settings::default();
    let mut e = SettingsEdit::new(&mut settings);
    e.consent_component(&plugin(), [1; 32], &Default::default());
    e.revoke_permissions(&plugin());
    assert_eq!(e.wasm_sha256(&plugin()), None);
}

use std::fs;
use std::path::Path;
use std::time::Duration;

use lyracord_api::{
    Manifest, Permission, PluginId, SettingError, SettingKey, SettingKind, SettingSpec,
    SettingValue, SettingsSchema,
};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{FileProblem, Settings, SettingsEdit, SettingsError, SettingsStore};

fn plugin() -> PluginId {
    "zoom".parse().expect("a valid id")
}

fn speed() -> SettingKey {
    "speed".parse().expect("a valid key")
}

fn manifest() -> Manifest {
    let speed = SettingSpec {
        key: speed(),
        label: "Speed".to_owned(),
        description: String::new(),
        kind: SettingKind::Integer {
            default: 3,
            min: 0,
            max: 1000,
        },
        needs_restart: false,
    };
    Manifest {
        id: plugin(),
        name: "Zoom".to_owned(),
        description: String::new(),
        version: semver::Version::new(1, 0, 0),
        authors: Vec::new(),
        required_sites: [].into(),
        optional_sites: [].into(),
        permissions: [Permission::Typing].into(),
        settings: SettingsSchema::new(vec![speed]).expect("a valid schema"),
    }
}

fn set_speed(store: &SettingsStore, value: i64) -> Result<super::Loaded, SettingsError> {
    store.update(|settings| settings.set_value(&manifest(), &speed(), SettingValue::Integer(value)))
}

fn speed_of(settings: &Settings) -> i64 {
    match settings.value(&manifest(), &speed()) {
        Ok(SettingValue::Integer(value)) => value,
        other => panic!("not a speed: {other:?}"),
    }
}

/// A store whose main file says speed 2 and whose backup says speed 1.
fn two_saves() -> (TempDir, SettingsStore) {
    let folder = TempDir::new().expect("a temporary folder");
    let store = SettingsStore::new(folder.path());
    set_speed(&store, 1).expect("first save");
    set_speed(&store, 2).expect("second save");
    (folder, store)
}

fn put(folder: &Path, name: &str, content: &str) {
    fs::write(folder.join(name), content).expect(name);
}

fn get(folder: &Path, name: &str) -> String {
    fs::read_to_string(folder.join(name)).expect(name)
}

#[test]
fn every_stored_choice_survives_a_reload() {
    let folder = TempDir::new().expect("a temporary folder");
    let store = SettingsStore::new(folder.path().join("not/created/yet"));
    let fresh = store.load().expect("an empty folder").settings;
    assert!(!fresh.is_wanted(&plugin()));
    assert_eq!(speed_of(&fresh), 3, "the schema's default");

    store
        .update(|settings| {
            settings.set_wanted(&plugin(), true);
            settings.grant(&plugin(), &[Permission::Typing, Permission::Storage].into());
            settings.set_active_theme(Some("dawn".to_owned()));
            settings.set_value(&manifest(), &speed(), SettingValue::Integer(7))
        })
        .expect("a save");

    let loaded = SettingsStore::new(store.folder()).load().expect("a reload");
    assert_eq!(loaded.recovery, None);
    let settings = loaded.settings;
    assert!(settings.is_wanted(&plugin()));
    assert_eq!(
        settings.granted(&plugin()),
        [Permission::Typing, Permission::Storage].into()
    );
    assert_eq!(settings.active_theme(), Some("dawn"));
    assert_eq!(speed_of(&settings), 7);
}

#[test]
fn unknown_fields_survive_a_rewrite_at_every_level() {
    let folder = TempDir::new().expect("a temporary folder");
    let mut content = json!({
        "schema_version": 1,
        "active_theme": null,
        "later": { "deep": [1, { "x": null }] },
        "plugins": {
            "zoom": {
                "enabled": false,
                "granted_permissions": ["later-permission", "typing"],
                "settings": { "speed": 4, "later-setting": 1.5 },
                "later": "kept"
            },
            "Not An Id": { "later": true }
        }
    });
    put(folder.path(), "settings.json", &content.to_string());
    let store = SettingsStore::new(folder.path());

    store
        .update(|settings| {
            settings.grant(&plugin(), &[Permission::Storage].into());
            settings.set_value(&manifest(), &speed(), SettingValue::Integer(5))
        })
        .expect("a save");

    content["plugins"]["zoom"]["settings"]["speed"] = json!(5);
    content["plugins"]["zoom"]["granted_permissions"] =
        json!(["later-permission", "storage", "typing"]);
    // Known fields left out of an entry are written with their defaults.
    content["plugins"]["Not An Id"] =
        json!({ "enabled": false, "granted_permissions": [], "settings": {}, "later": true });
    let written: Value = serde_json::from_str(&get(folder.path(), "settings.json")).expect("JSON");
    assert_eq!(written, content);
}

#[test]
fn revoking_removes_permissions_this_version_does_not_know() {
    let folder = TempDir::new().expect("a temporary folder");
    let content =
        r#"{"schema_version":1,"plugins":{"zoom":{"granted_permissions":["later","typing"]}}}"#;
    put(folder.path(), "settings.json", content);
    let store = SettingsStore::new(folder.path());

    store
        .update(|settings| {
            settings.revoke_permissions(&plugin());
            Ok(())
        })
        .expect("a save");

    let written: Value = serde_json::from_str(&get(folder.path(), "settings.json")).expect("JSON");
    assert_eq!(written["plugins"]["zoom"]["granted_permissions"], json!([]));
}

#[test]
fn a_newer_schema_is_read_but_never_written() {
    let readable = r#"{"schema_version":2,"active_theme":"dawn"}"#;
    let changed_shape = r#"{"schema_version":2,"plugins":[]}"#;
    for (content, theme) in [(readable, Some("dawn")), (changed_shape, None)] {
        let (folder, store) = two_saves();
        let backup = get(folder.path(), "settings.backup.json");
        put(folder.path(), "settings.json", content);

        match (store.load(), theme) {
            (Ok(loaded), Some(_)) => {
                assert!(loaded.settings.is_read_only());
                assert_eq!(loaded.settings.active_theme(), theme);
            }
            (Err(SettingsError::NewerSchema { found: 2 }), None) => {}
            (other, _) => panic!("{content}: {other:?}"),
        }
        let refused = set_speed(&store, 9);
        assert!(
            matches!(refused, Err(SettingsError::NewerSchema { found: 2 })),
            "{refused:?}"
        );
        assert_eq!(get(folder.path(), "settings.json"), content);
        assert_eq!(get(folder.path(), "settings.backup.json"), backup);
    }
}

#[test]
fn a_value_outside_the_schema_is_neither_saved_nor_read() {
    let (folder, store) = two_saves();
    let out_of_range = SettingError::OutOfRange {
        key: speed(),
        min: 0,
        max: 1000,
    };
    let before = get(folder.path(), "settings.json");
    let refused = set_speed(&store, 1001);
    assert!(
        matches!(&refused, Err(SettingsError::Setting(error)) if *error == out_of_range),
        "{refused:?}"
    );
    assert_eq!(get(folder.path(), "settings.json"), before);

    let wrong_type = SettingError::WrongType {
        key: speed(),
        expected: "a whole number",
    };
    for (stored, expected) in [
        ("1001", out_of_range),
        ("1.5", wrong_type.clone()),
        ("\"4\"", wrong_type.clone()),
        ("null", wrong_type),
    ] {
        let content = format!(
            r#"{{"schema_version":1,"plugins":{{"zoom":{{"settings":{{"speed":{stored}}}}}}}}}"#
        );
        put(folder.path(), "settings.json", &content);
        let loaded = store
            .load()
            .expect("one bad value does not damage the file");
        assert_eq!(loaded.recovery, None);
        assert_eq!(loaded.settings.value(&manifest(), &speed()), Err(expected));
    }
}

#[test]
fn a_write_protected_file_is_not_replaced() {
    let (folder, store) = two_saves();
    let path = folder.path().join("settings.json");
    let before = get(folder.path(), "settings.json");
    let mut permissions = fs::metadata(&path).expect("the main file").permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).expect("a read-only file");

    let refused = set_speed(&store, 9);
    assert!(
        matches!(refused, Err(SettingsError::WriteProtected { .. })),
        "{refused:?}"
    );
    assert_eq!(get(folder.path(), "settings.json"), before);
}

#[test]
fn a_busy_lock_is_an_error_and_reading_still_works() {
    let (_folder, store) = two_saves();
    let mut impatient = SettingsStore::new(store.folder());
    impatient.lock_wait = Duration::ZERO;
    store
        .update(|settings| {
            let refused = set_speed(&impatient, 9);
            assert!(
                matches!(refused, Err(SettingsError::Busy { .. })),
                "{refused:?}"
            );
            assert_eq!(speed_of(&impatient.load().expect("a read").settings), 2);
            settings.set_value(&manifest(), &speed(), SettingValue::Integer(4))
        })
        .expect("the holder's save");
    assert_eq!(
        speed_of(&set_speed(&impatient, 5).expect("a free lock").settings),
        5
    );
}

#[test]
fn a_finished_save_frees_the_lock_despite_an_inherited_descriptor() {
    let (_folder, mut store) = two_saves();
    store.lock_wait = Duration::ZERO;
    let lock = store.lock().expect("a free lock");
    // What a process started by another thread holds until it runs its own program.
    let _inherited = lock.0.try_clone().expect("a second descriptor");
    drop(lock);
    set_speed(&store, 9).expect("the lock is free again");
}
