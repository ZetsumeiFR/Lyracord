//! What `plugin.toml` can say, and what its author is told when it is wrong.
use lyracord_api::{ChoiceOption, SettingKind, SiteId};
use lyracord_wasm::{SandboxError, parse_manifest};
use std::error::Error;

const HEAD: &str = r#"
api-version = "1.0.0"
id = "guest"
name = "Guest"
version = "0.1.0"
permissions = ["message-send", "typing", "storage"]
"#;

fn problem(text: &str) -> String {
    let error = parse_manifest(text).unwrap_err();
    // The part shown in the client stays free of text from the file.
    assert_eq!(error.to_string(), "invalid plugin manifest");
    error.source().unwrap().to_string()
}

#[test]
fn ranges_choices_and_required_sites_are_read() {
    let manifest = parse_manifest(&format!(
        r#"{HEAD}
required-sites = ["message-send"]
[[settings]]
key = "count"
label = "Count"
default = 3
min = 1
max = 9
[[settings]]
key = "open"
label = "Open"
default = 3
min = 1
[[settings]]
key = "style"
label = "Style"
description = "How it looks"
default = "loud"
needs-restart = true
options = [{{ value = "loud", label = "Loud" }}, {{ value = "calm", label = "Calm" }}]
"#
    ))
    .unwrap();
    assert_eq!(manifest.required_sites, [SiteId::MessageSend].into());
    assert_eq!(manifest.optional_sites, [SiteId::Typing].into());
    let specs = manifest.settings.specs();
    let range = |min, max| SettingKind::Integer {
        default: 3,
        min,
        max,
    };
    assert_eq!(specs[0].kind, range(1, 9));
    assert_eq!(specs[1].kind, range(1, i64::MAX));
    let option = |value: &str, label: &str| ChoiceOption {
        value: value.into(),
        label: label.into(),
    };
    assert_eq!(
        specs[2].kind,
        SettingKind::Choice {
            default: "loud".into(),
            options: vec![option("loud", "Loud"), option("calm", "Calm")],
        }
    );
    assert!(specs[2].needs_restart && !specs[0].needs_restart);
}

#[test]
fn the_author_is_told_what_is_wrong() {
    let setting =
        |rest: &str| format!("{HEAD}[[settings]]\nkey = \"count\"\nlabel = \"Count\"\n{rest}\n");
    for (text, named) in [
        (HEAD.replace("\"typing\"", "\"network\""), "network"),
        (HEAD.replace("\"typing\"", "\"telemetry\""), "telemetry"),
        (HEAD.replace("\"typing\"", "\"storage\""), "storage"),
        (HEAD.replace("0.1.0", "one"), "version"),
        (HEAD.replace("\"guest\"", "\"My Guest\""), "My Guest"),
        (format!("{HEAD}colour = 1\n"), "colour"),
        (HEAD.replace("name = \"Guest\"\n", ""), "name"),
        (format!("{HEAD}required-sites = [\"ui\"]\n"), "ui"),
        (
            format!("{HEAD}required-sites = [\"upload-name\"]\n"),
            "upload-name",
        ),
        (
            format!("{HEAD}required-sites = [\"typing\", \"typing\"]\n"),
            "typing",
        ),
        (format!("{HEAD}required-sites = [\"moon\"]\n"), "moon"),
        (setting("default = 5\nmin = 9\nmax = 1"), "count"),
        (setting("default = 5\nmin = 6"), "count"),
        (setting("default = true\nmin = 6"), "count"),
        (setting("default = \"a\"\noptions = []"), "count"),
        (
            setting("default = \"a\"\noptions = [{ value = \"b\", label = \"B\" }]"),
            "count",
        ),
        (setting("default = 1.5"), "count"),
        (
            setting("default = 1").replace("\"count\"", "\"Count!\""),
            "Count!",
        ),
    ] {
        let told = problem(&text);
        assert!(told.contains(named), "{named:?} is not named: {told}");
    }
}

#[test]
fn another_api_version_is_told_before_unknown_fields() {
    let text = HEAD.replacen("1.0.0", "1.1.0", 1) + "later = true\n";
    assert!(matches!(parse_manifest(&text), Err(SandboxError::Version)));
}
