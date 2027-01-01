//! `lyracord plugin list`, `enable`, `disable` and `set`.

use std::path::Path;
use std::process::Command;

fn run(home: &Path, arguments: &[&str]) -> (bool, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_lyracord"))
        .arg("plugin")
        .args(arguments)
        .env("LYRACORD_HOME", home)
        .output()
        .unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (
        output.status.success(),
        text(output.stdout),
        text(output.stderr),
    )
}

fn line(home: &Path, start: &str) -> String {
    let (succeeded, list, _) = run(home, &["list"]);
    assert!(succeeded);
    let line = list
        .lines()
        .find(|line| line.trim_start().starts_with(start));
    line.unwrap_or_else(|| panic!("no {start} in {list}"))
        .to_owned()
}

#[test]
fn choices_are_kept_and_shown() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    assert!(line(home, "clear-urls").contains(" off "));
    assert!(run(home, &["enable", "clear-urls"]).0);
    assert!(line(home, "clear-urls").contains(" on "));
    assert!(run(home, &["disable", "clear-urls"]).0);
    assert!(line(home, "clear-urls").contains(" off "));

    assert!(line(home, "style").contains("\"random\""));
    assert!(run(home, &["set", "anonymise-file-names", "style", "timestamp"]).0);
    assert!(line(home, "style").contains("\"timestamp\""));
}

#[test]
fn what_does_not_exist_or_fit_is_refused_and_nothing_is_saved() {
    let folder = tempfile::tempdir().unwrap();
    let home = folder.path();
    for (arguments, expected) in [
        (&["enable", "clear-url"][..], "there is no plugin clear-url"),
        (
            &["set", "clear-urls", "style", "x"],
            "there is no setting style",
        ),
        (
            &["set", "anonymise-file-names", "style", "x"],
            "one of its listed options",
        ),
    ] {
        let (succeeded, _, errors) = run(home, arguments);
        assert!(
            !succeeded && errors.contains(expected),
            "{arguments:?}: {errors}"
        );
    }
    std::fs::create_dir_all(home.join("plugins/quiet-hours")).unwrap();
    for arguments in [
        &["enable", "quiet-hours"][..],
        &["disable", "quiet-hours"],
        &["set", "quiet-hours", "start", "22"],
    ] {
        let (succeeded, _, errors) = run(home, arguments);
        assert!(!succeeded, "{arguments:?}");
        for part in ["quiet-hours is installed", "cannot be turned on yet"] {
            assert!(errors.contains(part), "{arguments:?}: {errors}");
        }
    }
    assert!(!home.join("settings.json").exists());
    std::fs::write(home.join("settings.json"), "{").unwrap();
    std::fs::write(home.join("settings.backup.json"), "{").unwrap();
    let (succeeded, _, errors) = run(home, &["enable", "clear-urls"]);
    assert!(!succeeded && errors.contains("damaged"), "{errors}");
}
