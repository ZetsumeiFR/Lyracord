//! `lyracord plugin new`, `build` and `check`, run as an author runs them.

mod author;
use std::path::Path;

use author::Author;

const HEAD: &str = "use lyracord_sdk::*;\n#[derive(Default)]\nstruct Mine;\n";

fn message_plugin(body: &str) -> String {
    format!(
        "{HEAD}#[export]\nimpl Plugin for Mine {{
            fn message_send(&mut self, message: &MessageSend) -> Verdict<String> {{ {body} }}
        }}"
    )
}

#[test]
fn new_build_and_check_work_in_an_empty_folder_with_an_unusual_path() {
    let author = Author::new();
    author.write("Mes plugins é 🦀/.keep", "");
    let folder = "Mes plugins é 🦀";
    author
        .lyracord(folder, ["plugin", "new", "first-steps"])
        .accepts(&["lyracord plugin build"]);
    let project = format!("{folder}/first-steps");
    author.check(&project).refuses("lyracord plugin build");
    author
        .build(&project)
        .accepts(&["first-steps", "lyracord plugin check"]);
    author
        .check(&project)
        .accepts(&["check o/", "OK", "a folder named first-steps"]);
    // From another folder, with the path as an argument.
    author
        .lyracord("", ["plugin", "check", &project])
        .accepts(&["OK"]);
}

#[test]
fn new_refuses_bad_ids_and_leaves_what_exists_alone() {
    let author = Author::new();
    for id in [
        "", "Shout", "a b", "../up", "/tmp/x", "a/b", "é", "2fast", "a--b", "a\"b",
    ] {
        author
            .lyracord("", ["plugin", "new", id])
            .refuses("not a valid id");
    }
    author.write("mine/notes.txt", "keep");
    author.write("file", "keep");
    std::os::unix::fs::symlink("nowhere", author.path("link")).unwrap();
    for id in ["mine", "file", "link"] {
        author
            .lyracord("", ["plugin", "new", id])
            .refuses("already exists");
    }
    let names = |folder| {
        let entries = std::fs::read_dir(author.path(folder)).unwrap();
        let mut names: Vec<_> = entries.map(|one| one.unwrap().file_name()).collect();
        names.sort();
        names
    };
    assert_eq!(names(""), ["file", "link", "mine"]);
    assert_eq!(names("mine"), ["notes.txt"]);
}

#[test]
fn every_event_setting_storage_and_the_log_work_through_the_sdk() {
    let author = Author::new();
    author.project("complete", include_str!("author/complete.rs"));
    author.write("complete/plugin.toml", include_str!("author/complete.toml"));
    let said = author.build_and_check("complete");
    said.accepts(&[
        "enabled: true 3 loud 'quoted' and\\slashed; unknown None; wrong type None",
        "storage: None, then Some([1, 2, 3]), then None; too much refused: true",
        "message-send: \"Hello from lyracord plugin check\" became \"new in 1: Hello",
        "message-edit: \"Hello from lyracord plugin check\" became \"edit in 1: Hello",
        "message-send: \"\" blocked",
        "upload-name: \"photo.png\" became \"photo.png.txt\"",
        "typing: blocked",
        "settings: false 9 calm",
        "typing: passed",
        "disabled after 2 starts",
        "a replacement over 64 KiB",
        "OK",
    ]);
}

#[test]
fn a_missing_permission_is_named() {
    let author = Author::new();
    author.project("events", &message_plugin("Verdict::Pass"));
    author.build_and_check("events").accepts(&["OK"]);
    author.change("events/plugin.toml", "\"message-send\"", "");
    author.check("events").refuses("\"message-send\"");

    let source = message_plugin("storage::remove(&message.text).ok(); Verdict::Pass");
    author.project("keeper", &source);
    author.check("keeper").refuses("\"storage\"");
    let built = author.build("keeper");
    assert!(built.ok, "{}", built.err);
    // The same without the source, as a user receives it.
    std::fs::remove_file(author.path("keeper/Cargo.toml")).unwrap();
    author.check("keeper").refuses("\"storage\"");
}

#[test]
fn an_old_build_is_not_accepted() {
    let author = Author::new();
    author.project("stale", &message_plugin("Verdict::Pass"));
    author.build_and_check("stale").accepts(&["OK"]);
    author.write("stale/src/lib.rs", message_plugin("Verdict::Block"));
    author.check("stale").refuses("lyracord plugin build");
    author.build_and_check("stale").accepts(&["blocked", "OK"]);
    author.change("stale/plugin.toml", "0.1.0", "0.2.0");
    author.check("stale").refuses("lyracord plugin build");
    std::fs::remove_file(author.path("stale/Cargo.toml")).unwrap();
    author.check("stale").refuses("another plugin.toml");
}

#[test]
fn the_reason_of_a_failing_plugin_is_shown() {
    let author = Author::new();
    author.project("failing", &message_plugin("loop {}"));
    author
        .build_and_check("failing")
        .refuses("ran longer than a plugin may");
    for (body, told) in [
        ("panic!(\"no {}\", message.text)", "crashed"),
        (
            "Verdict::Replace(\"x\".repeat(message.text.len() * 1_000_000))",
            "16 MiB of memory",
        ),
    ] {
        author.write("failing/src/lib.rs", message_plugin(body));
        let said = author.build_and_check("failing");
        said.refuses(told);
        if told == "crashed" {
            assert!(
                said.whole().contains("no Hello from lyracord"),
                "{}",
                said.out
            );
        }
    }
}

#[test]
fn ordinary_start_up_work_fits_the_fuel_limit() {
    let author = Author::new();
    author.project("starter", include_str!("author/starter.rs"));
    author
        .build_and_check("starter")
        .accepts(&["ready: 2000 words", "OK"]);
}

#[test]
fn common_mistakes_get_a_useful_compiler_error() {
    let author = Author::new();
    author.project("mistaken", "");
    let good = message_plugin("Verdict::Pass");
    for (source, told) in [
        (good.replace("#[export]\n", ""), "#[lyracord_sdk::export]"),
        (good.replace("#[derive(Default)]\n", ""), "Default"),
        (
            good.replace("fn message_send", "fn message_sent"),
            "message_sent",
        ),
        (good.replace("fn message_send", "fn typing"), "\"typing\""),
        (good.replace("impl Plugin for", "impl"), "impl Plugin for"),
        (
            message_plugin("settings::get::<u8>(\"x\"); Verdict::Pass"),
            "a setting cannot be read as `u8`",
        ),
    ] {
        author.write("mistaken/src/lib.rs", source);
        author.build("mistaken").refuses(told);
    }
    let second = good.replace("Mine", "Other");
    let twice = format!("{good}\nmod other {{ {second} }}");
    author.write("mistaken/src/lib.rs", twice);
    author
        .build("mistaken")
        .refuses("only_one_export_in_a_plugin_crate");
    author.write("mistaken/src/lib.rs", &good);
    author.change("mistaken/Cargo.toml", "crate-type = [\"cdylib\"]", "");
    author.build("mistaken").refuses("crate-type");
}

#[test]
fn ids_of_built_in_plugins_are_refused_by_all_three_commands() {
    let author = Author::new();
    let good = include_str!("../../../templates/plugin/plugin.toml");
    for id in [
        "anonymise-file-names",
        "clear-urls",
        "image-zoom",
        "no-track",
        "send-timestamps",
        "shiki-codeblocks",
        "silent-typing",
    ] {
        let told = "part of Lyracord";
        author.lyracord("", ["plugin", "new", id]).refuses(told);
        assert!(!author.path(id).exists());
        let text = good.replace("\"example\"", &format!("{id:?}"));
        author.write("mine/plugin.toml", text);
        author.build("mine").refuses(told);
        author.check("mine").refuses(told);
    }
}

#[test]
fn both_ends_of_a_range_are_tried() {
    let author = Author::new();
    let body = "let n: i64 = settings::get(\"wave\").unwrap();
        Verdict::Replace((100 / n).to_string())";
    author.project("divider", &message_plugin(body));
    let toml = "divider/plugin.toml";
    author.change(toml, "default = \"o/\"", "default = 5\nmin = 1\nmax = 10");
    author
        .build_and_check("divider")
        .accepts(&["wave = 1", "\"100\"", "wave = 10", "\"10\""]);
    author.change(toml, "min = 1", "min = 0");
    let said = author.build_and_check("divider");
    said.refuses("crashed");
    assert!(said.out.contains("wave = 0"), "{}", said.out);
}

#[test]
fn a_finished_plugin_is_checked_with_a_word_on_what_cannot_be_seen() {
    let author = Author::new();
    author.project("finished", &message_plugin("Verdict::Pass"));
    let note = "without the source";
    let said = author.build_and_check("finished");
    assert!(said.ok && !said.out.contains(note), "{}", said.out);
    std::fs::remove_file(author.path("finished/Cargo.toml")).unwrap();
    author.check("finished").accepts(&["OK", note]);
}

#[test]
fn a_damaged_installation_is_not_blamed_on_the_plugin() {
    let author = Author::new();
    let good = include_str!("../../../templates/plugin/plugin.toml");
    author.write("some/plugin.toml", good);
    author.write("some/plugin.wasm", "never read");
    author.write("lyracord/libexec/lyracord-wasm-compiler", "another version");
    author.write("lyracord/bin/.keep", "");
    let program = author.path("lyracord/bin/lyracord");
    // Another process writes the copy. If this one did, a child that another test starts at the
    // same moment could still hold the file open, and Linux would refuse to run it.
    let copied = std::process::Command::new("cp")
        .args([Path::new(env!("CARGO_BIN_EXE_lyracord")), &program])
        .status()
        .unwrap();
    assert!(copied.success());
    let mut check = std::process::Command::new(program);
    author::run(check.args(["plugin", "check"]).arg(author.path("some")))
        .refuses("Install Lyracord again");
}

#[test]
fn what_the_client_would_refuse_is_refused_before_anything_is_built() {
    let author = Author::new();
    author.check("").refuses("lyracord plugin new");
    let good = include_str!("../../../templates/plugin/plugin.toml");
    for (from, to, told) in [
        ("id = \"example\"", "id = \"Example!\"", "Example!"),
        ("version = \"0.1.0\"", "version = \"soon\"", "soon"),
        (
            "api-version = \"1.0.0\"",
            "api-version = \"2.0.0\"",
            "\"1.0.0\"",
        ),
        ("default = \"o/\"", "default = 5\nmin = 9\nmax = 1", "wave"),
        ("\"message-send\"", "\"network\"", "network"),
        ("api-version", "api_version", "plugin.toml"),
    ] {
        assert!(good.contains(from));
        author.write("some/plugin.toml", good.replace(from, to));
        author.check("some").refuses(told);
        author.build("some").refuses(told);
    }
    author.write("some/plugin.toml", good);
    author.check("some").refuses("lyracord plugin build");
    author.write("some/plugin.wasm", vec![0; (4 << 20) + 1]);
    author.check("some").refuses("4194304 bytes");
    author.write("some/plugin.wasm", "not a component");
    author
        .check("some")
        .refuses("invalid WebAssembly component");
    std::fs::rename(author.path("some/plugin.wasm"), author.path("elsewhere")).unwrap();
    std::os::unix::fs::symlink("../elsewhere", author.path("some/plugin.wasm")).unwrap();
    author.check("some").refuses("linked");
}
