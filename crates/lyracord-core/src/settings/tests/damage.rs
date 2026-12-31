//! A main file, a backup, or both that cannot be used.

use super::*;

#[test]
fn a_damaged_main_file_loads_the_backup_and_is_kept_aside() {
    for damage in [
        "",
        "{\"schema_version\": 1, \"plug",
        "{}",
        "[]",
        r#"{"schema_version":0}"#,
        r#"{"schema_version":1,"plugins":{"zoom":{"enabled":"yes"}}}"#,
    ] {
        let (folder, store) = two_saves();
        put(folder.path(), "settings.json", damage);

        let loaded = store.load().expect("the backup");
        assert_eq!(speed_of(&loaded.settings), 1, "{damage}");
        let recovery = loaded.recovery.expect("a report");
        assert!(
            matches!(recovery.problem, FileProblem::Damaged { .. }),
            "{recovery:?}"
        );
        assert_eq!(recovery.kept_as, None);
        assert_eq!(
            get(folder.path(), "settings.json"),
            damage,
            "loading writes nothing"
        );

        let kept = folder.path().join("settings.damaged.json");
        let saved = set_speed(&store, 8).expect("a save on top of the backup");
        assert_eq!(saved.recovery.expect("a report").kept_as, Some(kept));
        assert_eq!(get(folder.path(), "settings.damaged.json"), damage);
        let repaired = store.load().expect("a repaired file");
        assert_eq!((speed_of(&repaired.settings), repaired.recovery), (8, None));
    }
}

#[test]
fn a_missing_main_file_beside_a_backup_is_reported() {
    let (folder, store) = two_saves();
    fs::remove_file(folder.path().join("settings.json")).expect("the main file");
    let loaded = store.load().expect("the backup");
    assert_eq!(speed_of(&loaded.settings), 1);
    assert_eq!(
        loaded.recovery.expect("a report").problem,
        FileProblem::Missing
    );
}

#[test]
fn a_damaged_main_file_without_a_good_backup_is_an_error_and_stays_in_place() {
    for backup in [Some("also broken"), None] {
        let (folder, store) = two_saves();
        put(folder.path(), "settings.json", "broken");
        let backup_path = folder.path().join("settings.backup.json");
        match backup {
            Some(content) => fs::write(&backup_path, content).expect("the backup"),
            None => fs::remove_file(&backup_path).expect("the backup"),
        }

        for result in [store.load(), set_speed(&store, 9)] {
            let Err(SettingsError::Damaged {
                main,
                backup: found,
            }) = result
            else {
                panic!("{result:?}");
            };
            assert!(matches!(main, FileProblem::Damaged { .. }));
            assert_eq!(matches!(found, FileProblem::Missing), backup.is_none());
        }
        assert_eq!(get(folder.path(), "settings.json"), "broken");
        assert_eq!(fs::read_to_string(&backup_path).ok().as_deref(), backup);
    }
}

/// Zoom is wanted with a permission, a speed and a theme; then the permission is taken back,
/// which leaves it in the backup only.
pub(super) fn revoked_after_a_grant() -> (TempDir, SettingsStore) {
    let folder = TempDir::new().expect("a temporary folder");
    let store = SettingsStore::new(folder.path());
    store
        .update(|settings| {
            settings.set_wanted(&plugin(), true);
            settings.grant(&plugin(), &[Permission::MessageSend].into());
            settings.set_active_theme(Some("dawn".to_owned()));
            settings.set_value(&manifest(), &speed(), SettingValue::Integer(7))
        })
        .expect("the grant");
    store
        .update(|settings| {
            settings.revoke_permissions(&plugin());
            Ok(())
        })
        .expect("the revocation");
    assert!(get(folder.path(), "settings.backup.json").contains("message-send"));
    (folder, store)
}

#[test]
fn a_revoked_permission_never_returns_through_the_backup() {
    for damage in [Some("{"), None] {
        let (folder, store) = revoked_after_a_grant();
        let main = folder.path().join("settings.json");
        let break_main = || match damage {
            Some(content) => fs::write(&main, content).expect("the main file"),
            None => fs::remove_file(&main).expect("the main file"),
        };
        break_main();

        for _ in 0..2 {
            let loaded = store.load().expect("the backup");
            assert_eq!(loaded.settings.granted(&plugin()), [].into());
            assert!(loaded.settings.is_wanted(&plugin()));
            assert_eq!(loaded.settings.active_theme(), Some("dawn"));
            assert_eq!(speed_of(&loaded.settings), 7);
            let recovery = loaded.recovery.expect("a report");
            assert_eq!(recovery.withdrawn, ["zoom".to_owned()].into());
            assert!(recovery.to_string().contains("zoom"));
        }

        let saved = store
            .update(|settings| {
                assert_eq!(settings.granted(&plugin()), [].into());
                settings.set_active_theme(Some("dusk".to_owned()));
                Ok(())
            })
            .expect("a theme change");
        let withdrawn = saved.recovery.expect("a report").withdrawn;
        assert_eq!(withdrawn, ["zoom".to_owned()].into());
        let repaired = store.load().expect("the repaired file");
        assert_eq!(repaired.recovery, None);
        assert_eq!(repaired.settings.granted(&plugin()), [].into());
        assert!(!get(folder.path(), "settings.json").contains("message-send"));

        break_main();
        let again = store.load().expect("the same backup");
        assert_eq!(again.settings.granted(&plugin()), [].into());
    }
}

#[test]
fn a_recovery_names_only_plugins_that_lost_a_permission_known_or_not() {
    let folder = TempDir::new().expect("a temporary folder");
    let backup = r#"{"schema_version":1,"plugins":{
        "one":{"granted_permissions":["typing"]},
        "two":{"granted_permissions":["later-permission"]},
        "three":{"enabled":true}}}"#;
    put(folder.path(), "settings.backup.json", backup);
    let store = SettingsStore::new(folder.path());
    let recovery = store.load().expect("the backup").recovery;
    let expected = ["one".to_owned(), "two".to_owned()].into();
    assert_eq!(recovery.expect("a report").withdrawn, expected);

    set_speed(&store, 4).expect("a save");
    assert!(!get(folder.path(), "settings.json").contains("later-permission"));
}

#[test]
fn a_known_field_written_twice_is_damage() {
    for content in [
        r#"{"schema_version":1,"plugins":{},"plugins":{}}"#,
        r#"{"schema_version":1,"plugins":{"zoom":{"enabled":false,"enabled":true}}}"#,
        r#"{"schema_version":1,"schema_version":1}"#,
        r#"{"schema_version":1,"plugins":{"zoom":{"enabled":false,"\u0065nabled":true}}}"#,
        r#"{"schema_version":1,"plugins":{"zoom":{},"zoom":{"enabled":true}}}"#,
    ] {
        let (folder, store) = two_saves();
        put(folder.path(), "settings.json", content);
        let loaded = store.load().expect("the backup");
        assert!(loaded.recovery.is_some(), "{content}");
    }
}

#[test]
fn an_old_copy_brings_choices_back_but_a_permission_only_when_granted_again() {
    let (folder, store) = revoked_after_a_grant();
    let backup = get(folder.path(), "settings.backup.json");
    let old = Settings::parse(backup.as_bytes())
        .ok()
        .expect("a good file");
    assert_eq!(old.granted(&plugin()), [Permission::MessageSend].into());
    put(folder.path(), "settings.json", "{");

    let saved = store
        .update(|settings| {
            settings.set_active_theme(old.active_theme().map(str::to_owned));
            settings.set_wanted(&plugin(), old.is_wanted(&plugin()));
            settings.set_value(&manifest(), &speed(), old.value(&manifest(), &speed())?)
        })
        .expect("a save from an old copy");
    assert_eq!(saved.settings.granted(&plugin()), [].into());
    assert_eq!(store.load().expect("a reload").settings, saved.settings);

    put(folder.path(), "settings.json", "{");
    store
        .update(|settings| {
            settings.grant(&plugin(), &[Permission::Typing].into());
            Ok(())
        })
        .expect("a new consent");
    let reopened = store.load().expect("a reload").settings;
    assert_eq!(reopened.granted(&plugin()), [Permission::Typing].into());
}
