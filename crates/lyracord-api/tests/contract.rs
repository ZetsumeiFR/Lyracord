//! Rules of the contract that a manifest author or a stored file can break.

use lyracord_api::{
    ChoiceOption, Permission, PluginId, SchemaError, SettingError, SettingKey, SettingKind,
    SettingSpec, SettingValue, SettingsSchema, SiteId,
};

fn key(text: &str) -> SettingKey {
    text.parse().expect("a valid key")
}

fn spec(name: &str, kind: SettingKind) -> SettingSpec {
    SettingSpec {
        key: key(name),
        label: name.to_owned(),
        description: String::new(),
        kind,
        needs_restart: false,
    }
}

fn integer(default: i64, min: i64, max: i64) -> SettingKind {
    SettingKind::Integer { default, min, max }
}

fn choice(default: &str, values: &[&str]) -> SettingKind {
    SettingKind::Choice {
        default: default.to_owned(),
        options: values
            .iter()
            .map(|value| ChoiceOption {
                value: (*value).to_owned(),
                label: value.to_uppercase(),
            })
            .collect(),
    }
}

#[test]
fn site_ids_are_exactly_the_eight_public_names() {
    let names: Vec<&str> = SiteId::ALL.iter().map(|site| site.as_str()).collect();
    assert_eq!(
        names,
        [
            "message-send",
            "upload-name",
            "typing",
            "telemetry",
            "ui",
            "palette",
            "image-viewer",
            "code-block",
        ]
    );
    for site in SiteId::ALL {
        assert_eq!(site.as_str().parse(), Ok(site));
    }
    assert!("access-gate".parse::<SiteId>().is_err());
}

#[test]
fn permission_names_parse_back_to_the_same_permission() {
    for permission in Permission::ALL {
        assert_eq!(permission.as_str().parse(), Ok(permission));
    }
    assert!("incoming-message".parse::<Permission>().is_err());
}

#[test]
fn plugin_ids_are_safe_as_folder_names() {
    let longest = "a".repeat(64);
    for good in ["a", "clear-urls", "plugin2", longest.as_str()] {
        let id: PluginId = good.parse().expect(good);
        assert_eq!(id.as_str(), good);
    }
    let too_long = "a".repeat(65);
    for bad in [
        "",
        "..",
        "a/b",
        "a\\b",
        "Clear",
        "-a",
        "a-",
        "a--b",
        "2a",
        "a b",
        "é",
        "a\n",
        too_long.as_str(),
    ] {
        assert!(bad.parse::<PluginId>().is_err(), "{bad:?} was accepted");
    }
}

#[test]
fn a_schema_that_contradicts_itself_is_refused() {
    let twice = SettingKind::Bool { default: false };
    let cases = [
        (
            vec![spec("a", twice.clone()), spec("a", twice)],
            SchemaError::DuplicateKey { key: key("a") },
        ),
        (
            vec![spec("a", integer(0, 5, 1))],
            SchemaError::EmptyRange { key: key("a") },
        ),
        (
            vec![spec("a", integer(9, 1, 5))],
            SchemaError::BadDefault { key: key("a") },
        ),
        (
            vec![spec("a", choice("x", &["y"]))],
            SchemaError::BadDefault { key: key("a") },
        ),
        (
            vec![spec("a", choice("y", &["y", "y"]))],
            SchemaError::DuplicateOption {
                key: key("a"),
                value: "y".to_owned(),
            },
        ),
    ];
    for (specs, expected) in cases {
        assert_eq!(SettingsSchema::new(specs), Err(expected));
    }
}

#[test]
fn values_are_checked_against_their_setting() {
    let schema = SettingsSchema::new(vec![
        spec("on", SettingKind::Bool { default: true }),
        spec("speed", integer(3, 1, 5)),
        spec(
            "word",
            SettingKind::Text {
                default: String::new(),
            },
        ),
        spec("mode", choice("fast", &["fast", "slow"])),
    ])
    .expect("a valid schema");
    let text = |value: &str| SettingValue::Text(value.to_owned());

    for (name, value) in [
        ("on", SettingValue::Bool(false)),
        ("speed", SettingValue::Integer(1)),
        ("speed", SettingValue::Integer(5)),
        ("word", text("anything")),
        ("mode", text("slow")),
    ] {
        assert_eq!(schema.check(&key(name), &value), Ok(()), "{name}");
    }
    let out_of_range = SettingError::OutOfRange {
        key: key("speed"),
        min: 1,
        max: 5,
    };
    for (name, value, expected) in [
        (
            "on",
            text("true"),
            SettingError::WrongType {
                key: key("on"),
                expected: "true or false",
            },
        ),
        ("speed", SettingValue::Integer(0), out_of_range.clone()),
        ("speed", SettingValue::Integer(6), out_of_range),
        (
            "mode",
            text("medium"),
            SettingError::NotAnOption { key: key("mode") },
        ),
        (
            "gone",
            SettingValue::Bool(true),
            SettingError::Unknown { key: key("gone") },
        ),
    ] {
        assert_eq!(schema.check(&key(name), &value), Err(expected));
    }
}
