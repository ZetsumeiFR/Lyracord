//! Values this version does not know, compared as text: two numbers can differ and still parse
//! to the same float.

use super::*;

const VALUES: [&str; 14] = [
    "123456789012345.67",
    "18446744073709551617",
    "-9223372036854775809",
    "0.1000000000000000055511151231257827",
    "1E400",
    "1e5",
    "1E+05",
    "2.50e-3",
    "-0",
    "-0.0",
    "1.0",
    r#""\u0041\/""#,
    r#"{"z": 1.10, "a": [-0, {"z": 100000000000000000000000}], "z": null}"#,
    r#"{"$serde_json::private::Number": "1", "$serde_json::private::RawValue": "2"}"#,
];

#[test]
fn unknown_values_survive_a_save_exactly_as_written() {
    for value in VALUES {
        let folder = TempDir::new().expect("a temporary folder");
        let content = format!(
            r#"{{"later-root": {value}, "schema_version": 1, "plugins": {{"zoom": {{
                "later-plugin": {value}, "settings": {{"later-setting": {value}}}}}}}}}"#
        );
        put(folder.path(), "settings.json", &content);
        let store = SettingsStore::new(folder.path());
        for speed in [4, 5] {
            let saved = set_speed(&store, speed).unwrap_or_else(|error| panic!("{value}: {error}"));
            assert_eq!((speed_of(&saved.settings), saved.recovery), (speed, None));
            let written = get(folder.path(), "settings.json");
            for name in ["later-root", "later-plugin", "later-setting"] {
                let expected = format!("\"{name}\": {value}");
                assert!(written.contains(&expected), "{expected} not in {written}");
            }
        }
        assert_eq!(speed_of(&store.load().expect("a reload").settings), 5);
    }
}

/// Names serde_json gives a meaning of its own, at the first and at a later place, also nested.
const RESERVED: [&str; 6] = [
    r#"{"$serde_json::private::RawValue": "27"}"#,
    r#"{"a": 1, "$serde_json::private::RawValue": "27"}"#,
    r#"{"$serde_json::private::RawValue": {"not": "text"}}"#,
    r#"{"$serde_json::private::Number": "x"}"#,
    r#"[{"a": {"$serde_json::private::RawValue": "27"}}]"#,
    r#"{"a": [{"$serde_json::private::Number": "1", "a": 2, "a": 3}]}"#,
];

fn at_every_level(value: &str) -> String {
    format!(
        r#"{{"later": {value}, "schema_version": 1, "plugins": {{"zoom": {{
            "later": {value}, "settings": {{"later": {value}}}}}}}}}"#
    )
}

#[test]
fn no_name_inside_an_unknown_value_has_a_meaning() {
    for value in RESERVED {
        let (folder, store) = two_saves();
        put(folder.path(), "settings.json", &at_every_level(value));
        assert_eq!(store.load().expect(value).recovery, None, "{value}");
        set_speed(&store, 5).expect(value);
        let written = get(folder.path(), "settings.json");
        assert_eq!(written.matches(value).count(), 3, "{value} in {written}");
    }
}

#[test]
fn a_known_setting_never_reads_an_object_as_its_value() {
    for value in RESERVED {
        let folder = TempDir::new().expect("a temporary folder");
        let content = format!(
            r#"{{"schema_version":1,"plugins":{{"zoom":{{"settings":{{"speed":{value}}}}}}}}}"#
        );
        put(folder.path(), "settings.json", &content);
        let loaded = SettingsStore::new(folder.path()).load().expect(value);
        let found = loaded.settings.value(&manifest(), &speed());
        assert!(
            matches!(found, Err(SettingError::WrongType { .. })),
            "{value}: {found:?}"
        );
    }
}

#[test]
fn unknown_entries_keep_their_order_their_names_and_their_repetitions() {
    let folder = TempDir::new().expect("a temporary folder");
    let content = r#"{
  "schema_version": 1,
  "active_theme": null,
  "plugins": {
    "zoom": {
      "enabled": false,
      "granted_permissions": [],
      "settings": {
        "z": -0,
        "speed": 4,
        "a": 1E+05,
        "z": {"b":  1,
"a": 2},
        "\u007a": 3
      },
      "z": 1,
      "a": 2,
      "z": 1.0,
      "\ud800": "\ud800"
    },
    "alpha": {
      "enabled": false,
      "granted_permissions": [],
      "settings": {}
    }
  },
  "z": 1,
  "a": 2,
  "z": 1.0
}
"#;
    put(folder.path(), "settings.json", content);
    let store = SettingsStore::new(folder.path());
    for speed in [5, 4] {
        set_speed(&store, speed).expect("a save");
        let expected = content.replace("\"speed\": 4", &format!("\"speed\": {speed}"));
        assert_eq!(get(folder.path(), "settings.json"), expected);
    }
}

#[test]
fn deep_nesting_is_kept_or_refused_without_exhausting_the_stack() {
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    let (folder, store) = two_saves();
    put(folder.path(), "settings.json", &at_every_level(&deep));
    set_speed(&store, 5).expect("a save");
    assert_eq!(store.load().expect("a reload").recovery, None);
    assert_eq!(
        get(folder.path(), "settings.json").matches(&deep).count(),
        3
    );

    let setting =
        format!(r#"{{"schema_version":1,"plugins":{{"zoom":{{"settings":{{"speed":{deep}}}}}}}}}"#);
    put(folder.path(), "settings.json", &setting);
    let loaded = store
        .load()
        .expect("one bad value does not damage the file");
    let found = loaded.settings.value(&manifest(), &speed());
    assert!(matches!(found, Err(SettingError::WrongType { .. })));

    for damage in [
        format!(r#"{{"schema_version":1,"plugins":{{"zoom":{{"enabled":{deep}}}}}}}"#),
        format!(r#"{{"schema_version":1,"plugins":{{"zoom":{{"granted_permissions":{deep}}}}}}}"#),
        format!(r#"{{"schema_version":1,"plugins":{deep}}}"#),
        format!(r#"{{"schema_version":1,"later":{}"#, "[".repeat(100_000)),
        deep,
    ] {
        put(folder.path(), "settings.json", &damage);
        assert!(store.load().expect("the backup").recovery.is_some());
    }
}

#[test]
fn a_known_setting_stored_twice_is_refused_until_a_value_is_chosen() {
    let folder = TempDir::new().expect("a temporary folder");
    let content = r#"{"schema_version":1,"plugins":{"zoom":{"settings":
        {"a": 1, "speed": 4, "b": 2, "\u0073peed": 5}}}}"#;
    put(folder.path(), "settings.json", content);
    let store = SettingsStore::new(folder.path());
    let repeated = Err(SettingError::Repeated { key: speed() });

    let saved = store.update(|settings| {
        settings.set_active_theme(Some("dawn".to_owned()));
        Ok(())
    });
    let settings = saved.expect("an unrelated save").settings;
    assert_eq!(settings.value(&manifest(), &speed()), repeated);
    assert!(get(folder.path(), "settings.json").contains(r#""\u0073peed": 5"#));

    set_speed(&store, 6).expect("a choice");
    assert_eq!(speed_of(&store.load().expect("a reload").settings), 6);
    let written = get(folder.path(), "settings.json");
    let names: Vec<_> = ["\"a\"", "\"speed\"", "\"b\""]
        .map(|name| written.find(name))
        .into();
    assert!(names.is_sorted() && names[0].is_some(), "{written}");
    assert!(!written.contains("u0073"), "{written}");
}
