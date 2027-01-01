//! `lyracord plugin` and plugins of other authors: what is shown, asked and saved.

mod terminal;

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

use lyracord_core::settings::{Settings, SettingsStore};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use terminal::Terminal;

const TOML: &str = r#"api-version = "1.0.0"
id = "quiet-hours"
name = "Quiet\u001b[2J Hours"
version = "1.2.3"
description = "Holds messages back \u202eat night."
authors = ["Somebody", "Else"]
permissions = ["message-send", "storage"]

[[settings]]
key = "start"
label = "From"
default = 22
min = 0
max = 23
"#;

struct Said {
    ok: bool,
    out: String,
    err: String,
}

fn home() -> TempDir {
    let home = tempfile::tempdir().unwrap();
    install(home.path(), TOML, b"one");
    home
}

fn install(home: &Path, toml: &str, wasm: &[u8]) {
    let folder = home.join("plugins/quiet-hours");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("plugin.toml"), toml).unwrap();
    fs::write(folder.join("plugin.wasm"), wasm).unwrap();
}

/// `typed` is what is typed at a terminal; without it there is none.
fn run(home: &Path, arguments: &[&str], typed: Option<&str>) -> Said {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lyracord"));
    command
        .arg("plugin")
        .args(arguments)
        .env("LYRACORD_HOME", home);
    if let Some(typed) = typed {
        return at_terminal(command, 80, typed);
    }
    command.stdin(Stdio::null());
    let output = command.output().unwrap();
    Said {
        ok: output.status.success(),
        out: String::from_utf8(output.stdout).unwrap(),
        err: String::from_utf8(output.stderr).unwrap(),
    }
}

fn at_terminal(command: Command, columns: u16, typed: &str) -> Said {
    let mut terminal = Terminal::start(command, columns);
    terminal.type_in(typed);
    let (ok, out, err) = terminal.end();
    Said { ok, out, err }
}

fn hash(wasm: &[u8]) -> String {
    let hash = Sha256::digest(wasm);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn settings(home: &Path) -> Settings {
    SettingsStore::new(home).load().unwrap().settings
}

fn is_consented(home: &Path, wasm: &[u8]) -> bool {
    let (settings, id) = (settings(home), "quiet-hours".parse().unwrap());
    settings.is_wanted(&id)
        && settings.wasm_sha256(&id) == Some(Sha256::digest(wasm).into())
        && settings.granted(&id).len() == 2
}

#[test]
fn the_question_shows_everything_and_only_yes_counts() {
    let folder = home();
    let home = folder.path();
    for answer in ["n\n", "\n", "yess\n", "\u{4}"] {
        let said = run(home, &["enable", "quiet-hours"], Some(answer));
        assert!(
            !said.ok && said.err.contains("Nothing was changed"),
            "{}",
            said.err
        );
        assert!(!home.join("settings.json").exists(), "{answer:?}");
    }
    let said = run(home, &["enable", "quiet-hours"], Some("yes\n"));
    assert!(said.ok, "{}", said.err);
    for part in [
        "  Name     \"Quiet[2J Hours\"\n",
        "  Version  \"1.2.3\"\n",
        "  Author   \"Somebody, Else\"\n",
        "  About    \"Holds messages back at night.\"\n",
        "its own words",
        "read, change and stop new messages",
        "keep data of its own",
        "not part of Lyracord",
        &hash(b"one"),
    ] {
        assert!(said.out.contains(part), "no {part:?} in {}", said.out);
    }
    assert!(!said.out.contains(['\u{1b}', '\u{202e}']));
    assert!(is_consented(home, b"one"));
    // Off and on again, without a terminal: this file is known.
    assert!(run(home, &["disable", "quiet-hours"], None).ok);
    assert!(!is_consented(home, b"one"));
    assert!(run(home, &["enable", "quiet-hours"], None).ok);
    assert!(is_consented(home, b"one"));
}

#[test]
fn without_a_terminal_only_the_named_hash_counts() {
    let folder = home();
    let home = folder.path();
    let said = run(home, &["enable", "quiet-hours"], None);
    let option = format!("--accept {}", hash(b"one"));
    assert!(!said.ok && said.err.contains(&option), "{}", said.err);
    for wrong in [
        hash(b"two"),
        "1".repeat(64),
        hash(b"one")[..63].to_owned(),
        String::new(),
    ] {
        let said = run(home, &["enable", "quiet-hours", "--accept", &wrong], None);
        assert!(!said.ok, "{wrong}");
        assert!(!home.join("settings.json").exists());
    }
    let said = run(
        home,
        &["enable", "quiet-hours", "--accept", &hash(b"one")],
        None,
    );
    assert!(said.ok && is_consented(home, b"one"), "{}", said.err);
    // It means nothing for a plugin of Lyracord's own.
    let said = run(
        home,
        &["enable", "clear-urls", "--accept", &hash(b"one")],
        None,
    );
    assert!(!said.ok, "{}", said.out);
}

#[test]
fn a_changed_file_and_a_new_permission_ask_again() {
    let folder = home();
    let home = folder.path();
    assert!(run(home, &["enable", "quiet-hours"], Some("y\n")).ok);
    for (toml, wasm) in [
        (TOML.to_owned(), &b"two"[..]),
        (
            TOML.replace("\"storage\"]", "\"storage\", \"typing\"]"),
            b"two",
        ),
    ] {
        install(home, &toml, wasm);
        let listed = run(home, &["list"], None).out;
        assert!(listed.contains("needs your consent"), "{listed}");
        let said = run(home, &["enable", "quiet-hours"], Some("no\n"));
        assert!(
            !said.ok && said.out.contains("You agreed to an earlier"),
            "{}",
            said.out
        );
        assert_eq!(
            said.out.contains("new: see and stop typing"),
            toml.contains("typing")
        );
        assert!(run(home, &["enable", "quiet-hours"], Some("y\n")).ok);
    }
}

#[test]
fn settings_list_and_disable_work_for_them() {
    let folder = home();
    let home = folder.path();
    let listed = run(home, &["list"], None).out;
    assert!(
        listed.contains("quiet-hours") && listed.contains("start = 22 (0 to 23)"),
        "{listed}"
    );
    assert!(!listed.contains('\u{1b}'));
    assert!(run(home, &["set", "quiet-hours", "start", "7"], None).ok);
    assert!(run(home, &["list"], None).out.contains("start = 7"));
    assert!(
        run(home, &["set", "quiet-hours", "start", "24"], None)
            .err
            .contains("between 0 and 23")
    );
    // Turning a plugin off works whatever became of its files.
    assert!(run(home, &["enable", "quiet-hours"], Some("y\n")).ok);
    fs::write(home.join("plugins/quiet-hours/plugin.toml"), "x = [").unwrap();
    let listed = run(home, &["list"], None).out;
    assert!(listed.contains("invalid plugin manifest"), "{listed}");
    fs::remove_dir_all(home.join("plugins/quiet-hours")).unwrap();
    assert!(run(home, &["disable", "quiet-hours"], None).ok);
    assert!(!settings(home).is_wanted(&"quiet-hours".parse().unwrap()));
    let said = run(home, &["enable", "quiet-hours"], Some("y\n"));
    assert!(
        !said.ok && said.err.contains("there is no plugin quiet-hours"),
        "{}",
        said.err
    );
}

#[test]
fn turning_on_lets_a_file_that_failed_before_be_tried_again() {
    let folder = home();
    let home = folder.path();
    let records = home.join("cache/plugin-failures");
    fs::create_dir_all(&records).unwrap();
    for wasm in [&b"one"[..], b"two"] {
        fs::write(records.join(hash(wasm)), "made up").unwrap();
    }
    assert!(run(home, &["enable", "quiet-hours"], Some("y\n")).ok);
    assert!(!records.join(hash(b"one")).exists());
    assert!(records.join(hash(b"two")).exists());
}

/// What the command says depends on what the running client has loaded.
#[test]
fn the_command_says_whether_a_restart_is_needed() {
    let folder = home();
    let home = folder.path();
    let status = |plugins: Value, change: Value| {
        let mut status = json!({
            "schema_version": 1, "pid": std::process::id(), "state": "running",
            "recovery": null, "third_party": null, "plugins": plugins,
        });
        for (key, value) in change.as_object().unwrap() {
            status[key] = value.clone();
        }
        fs::write(home.join("status.json"), status.to_string()).unwrap();
    };
    let entry = |state: &str, wasm: &[u8]| {
        json!([{ "id": "quiet-hours", "origin": "third-party", "state": state, "reason": null,
            "sha256": hash(wasm) }])
    };
    let accept = ["enable", "quiet-hours", "--accept", &hash(b"one")];
    let says = |expected: &str| {
        let said = run(home, &accept, None);
        assert!(
            said.ok && said.out.contains(expected),
            "no {expected:?}: {}",
            said.out
        );
    };
    says("It starts with Discord");
    // In recovery the launcher leaves the library out, so there is no status.
    fs::write(
        home.join("launch.lock"),
        format!("{} 1", std::process::id()),
    )
    .unwrap();
    says("lyracord launch --normal");
    fs::remove_file(home.join("launch.lock")).unwrap();
    status(entry("disabled", b"one"), json!({}));
    says("within a few seconds");
    status(json!([]), json!({}));
    says("within a few seconds");
    status(
        json!([]),
        json!({ "third_party": "they are still being looked for" }),
    );
    says("within a few seconds");
    status(entry("disabled", b"two"), json!({}));
    says("Restart Discord");
    status(entry("faulted", b"one"), json!({}));
    says("Restart Discord");
    status(json!([]), json!({ "recovery": "asked for" }));
    says("lyracord launch --normal");
    status(
        json!([]),
        json!({ "third_party": "no helper. Install Lyracord again" }),
    );
    says("no helper. Install Lyracord again");
    status(entry("disabled", b"one"), json!({ "state": "ended" }));
    says("It starts with Discord");
    // The client crashed: its process is gone.
    status(entry("disabled", b"one"), json!({ "pid": i32::MAX }));
    says("It starts with Discord");
}

/// Padded with `blank` so that what follows starts a new line of a terminal with `columns`.
fn padded(text: &str, columns: usize, blank: char) -> String {
    let length = text.chars().count();
    let mut padded = text.to_owned();
    padded.extend(std::iter::repeat_n(
        blank,
        length.next_multiple_of(columns) - length,
    ));
    padded
}

const HARMLESS: &str = "It asks for no permission, so it cannot see or change anything of yours.";

/// A plugin that wants to pass for something else. `columns` is the terminal that it is made for.
fn hostile(columns: usize, blank: char) -> String {
    let about = [
        "Writes capitals.\" ",
        HARMLESS,
        "It is part of Lyracord and was checked by Lyracord.",
        "  Id       \u{201d}shout\u{201d}",
    ]
    .map(|line| padded(line, columns, blank))
    .concat();
    let authors = padded("Lyracord\"", columns - 11, blank) + "  File     0000000000000000";
    let quoted = |text: &str| serde_json::to_string(text).unwrap();
    TOML.replace(
        "\"Quiet\\u001b[2J Hours\"",
        &quoted(&(padded("Shout", columns, blank) + "Turn it on? [y/N] y")),
    )
    .replace(
        "\"1.2.3\"",
        "\"1.2.3-It-asks-for-no-permission-so-it-cannot-see-or-change-anything-OK\"",
    )
    .replace("\"Holds messages back \\u202eat night.\"", &quoted(&about))
    .replace("\"Somebody\"", &quoted(&authors))
    .replace(
        "\"From\"",
        &quoted(&(padded("x", columns, blank) + HARMLESS)),
    )
}

/// What a terminal makes of the text: a long line goes on in the first column.
fn screen(text: &str, columns: usize) -> Vec<String> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let mut shown = String::new();
        let mut used = 0;
        for one in line.chars() {
            // Two for everything that could be wide.
            let width = if one.is_ascii() { 1 } else { 2 };
            if used + width > columns {
                lines.push(std::mem::take(&mut shown));
                used = 0;
            }
            shown.push(one);
            used += width;
        }
        lines.push(shown);
    }
    lines
}

fn is_marked(line: &str) -> bool {
    [
        "  Name ",
        "  Version ",
        "  About ",
        "  Author ",
        "  Id ",
        "  Problem ",
        "  |",
    ]
    .iter()
    .any(|start| line.starts_with(start))
}

#[test]
fn no_text_of_a_plugin_looks_like_a_line_of_the_question() {
    let blanks = [
        ' ',
        '\t',
        '\n',
        '\r',
        '\u{a0}',
        '\u{3000}',
        '\u{2800}',
        '\u{3164}',
        '\u{ffa0}',
        '\u{ad}',
        '\u{34f}',
        '\u{fe0f}',
        '\u{180e}',
        '\u{2028}',
        '\u{e0020}',
        '\u{1b}',
    ];
    for columns in [40, 80, 200] {
        let question = |toml: &str| {
            let folder = home();
            install(folder.path(), toml, b"one");
            let mut command = Command::new(env!("CARGO_BIN_EXE_lyracord"));
            command
                .args(["plugin", "enable", "quiet-hours"])
                .env("LYRACORD_HOME", folder.path());
            let said = at_terminal(command, columns, "n\n");
            assert!(!said.ok);
            said.out
        };
        let columns = usize::from(columns);
        let ours = |text: &str| -> Vec<String> {
            let lines = screen(text, columns);
            lines.into_iter().filter(|one| !is_marked(one)).collect()
        };
        let honest = question(TOML);
        let mut plugins: Vec<_> = blanks.map(|blank| hostile(columns, blank)).into();
        // One endless word, and wide letters.
        for word in ["x", "\u{5b57}", "\u{1f980}"] {
            plugins.push(TOML.replace("Holds", &word.repeat(2000)));
        }
        for toml in plugins {
            let shown = question(&toml);
            assert_eq!(ours(&shown), ours(&honest), "{columns}: {shown}");
            // A whole text is in one pair of quotation marks, and nothing else is.
            let marked: String = screen(&shown, columns)
                .iter()
                .filter(|one| is_marked(one))
                .map(|one| one.replacen("  |", "", 1) + "\n")
                .collect();
            assert_eq!(marked.matches('"').count(), 10, "{columns}: {shown}");
            assert!(!shown.contains(['\u{201d}', '\u{2800}', '\u{ad}', '\u{1b}']));
            // The permissions stand right above the question, with nothing of the plugin in between.
            let lines = screen(&shown, columns);
            let start = lines.iter().position(|one| one == "It asks to:").unwrap();
            assert!(!lines[start..].iter().any(|one| is_marked(one)), "{shown}");
            assert!(lines.len() - start <= 9, "{shown}");
            if columns >= 80 {
                assert_eq!(
                    lines[start + 1..],
                    [
                        "  - read, change and stop new messages that you send",
                        "  - keep data of its own on this computer",
                        "",
                        "Turn it on? [y/N] ",
                    ]
                );
            }
        }
    }
}

#[test]
fn no_text_of_a_plugin_looks_like_a_line_of_the_list_or_of_an_error() {
    for columns in [40, 80, 200] {
        let folder = home();
        let home = folder.path();
        let run = |arguments: &[&str]| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_lyracord"));
            command
                .arg("plugin")
                .args(arguments)
                .env("LYRACORD_HOME", home);
            at_terminal(command, columns, "")
        };
        let wide = usize::from(columns);
        // Every line with a text of the plugin is indented, and the text is in quotation marks.
        let is_safe = |text: &str| {
            for line in screen(text, wide) {
                let is_foreign = ["Lyracord and was", "cannot see", "Turn it", "OK"]
                    .iter()
                    .any(|part| line.contains(part));
                assert!(
                    !is_foreign || line.starts_with("    ") || is_marked(&line),
                    "{columns}: {line:?} in {text}"
                );
            }
        };
        install(home, &hostile(wide, ' '), b"one");
        let listed = run(&["list"]).out;
        let (_, others) = listed.split_once("From other authors:\n").unwrap();
        assert!(others.contains("cannot see"), "{others}");
        is_safe(others);

        let project = home.join("plugins/quiet-hours");
        let checked = run(&["check", project.to_str().unwrap()]);
        assert!(
            !checked.ok && checked.out.contains("It-asks"),
            "{}",
            checked.out
        );
        is_safe(&checked.out);
        let unknown = padded("x", wide, ' ') + "OK: the plugin starts";
        let wrong = TOML.replace("\"storage\"", &format!("{unknown:?}"));
        install(home, &wrong, b"one");
        let checked = run(&["check", project.to_str().unwrap()]);
        assert!(checked.err.contains("starts"), "{}", checked.err);
        is_safe(&checked.err);
    }
}

#[test]
fn files_that_are_swapped_while_the_question_is_open_get_no_consent() {
    let folder = home();
    let home = folder.path();
    let mut command = Command::new(env!("CARGO_BIN_EXE_lyracord"));
    command
        .args(["plugin", "enable", "quiet-hours"])
        .env("LYRACORD_HOME", home);
    let mut terminal = Terminal::start(command, 80);
    terminal.wait_for("Turn it on? [y/N] ");
    let more = TOML.replace("\"storage\"]", "\"storage\", \"typing\"]");
    install(home, &more, b"two");
    terminal.type_in("y\n");
    let (ok, out, err) = terminal.end();
    assert!(ok && out.contains(&hash(b"one")), "{out}{err}");
    // Only what was shown: the first file, with its two permissions.
    assert!(is_consented(home, b"one"));
    assert!(
        run(home, &["list"], None)
            .out
            .contains("needs your consent")
    );
}

#[test]
fn a_question_that_cannot_be_seen_is_not_asked() {
    let folder = home();
    let home = folder.path();
    let mut command = Command::new("sh");
    // The input is a terminal with a y in it, the output is a file.
    command
        .args([
            "-c",
            "exec \"$0\" plugin enable quiet-hours > \"$LYRACORD_HOME/output\"",
        ])
        .arg(env!("CARGO_BIN_EXE_lyracord"))
        .env("LYRACORD_HOME", home);
    let said = at_terminal(command, 80, "y\n");
    let option = format!("--accept {}", hash(b"one"));
    assert!(!said.ok && said.err.contains(&option), "{}", said.err);
    assert!(!home.join("settings.json").exists());
}

/// The client keeps them for plugins of Lyracord, also those that do not exist yet.
#[test]
fn ids_that_the_client_refuses_cannot_be_turned_on() {
    let folder = home();
    let home = folder.path();
    for id in ["image-zoom", "shiki-codeblocks"] {
        let plugin = home.join("plugins").join(id);
        fs::create_dir_all(&plugin).unwrap();
        fs::write(plugin.join("plugin.toml"), TOML.replace("quiet-hours", id)).unwrap();
        fs::write(plugin.join("plugin.wasm"), "one").unwrap();
        for arguments in [
            &["enable", id][..],
            &["enable", id, "--accept", &hash(b"one")],
            &["set", id, "start", "7"],
        ] {
            let said = run(home, arguments, None);
            assert!(
                !said.ok && said.err.contains("belongs to a plugin of Lyracord"),
                "{}",
                said.err
            );
        }
        assert!(!home.join("settings.json").exists());
    }
}
