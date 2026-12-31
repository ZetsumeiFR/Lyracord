//! Every kind of answer, from the fixture locators on this test program itself.

use clap::Parser;
use serde_json::{Value, json};

use super::*;

#[path = "../../tests/fixture/mod.rs"]
mod fixture;

#[derive(Parser)]
struct Line {
    #[command(flatten)]
    arguments: Arguments,
}

fn check(arguments: &[&str]) -> (bool, String) {
    let program = std::env::current_exe().expect("this program has a file");
    let line = Line::try_parse_from(
        [program.clone().into_os_string(), program.into_os_string()]
            .into_iter()
            .chain(arguments.iter().map(Into::into)),
    )
    .unwrap_or_else(|error| panic!("{error}"));
    let mut output = Vec::new();
    let ready = run(&line.arguments, &fixture::SITES, &mut output).expect("an answer");
    (ready, String::from_utf8(output).expect("text"))
}

#[test]
fn prints_one_line_for_each_site() {
    let (ready, text) = check(&[]);
    assert!(!ready);
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len(), 8, "{text}");
    for (line, expected) in lines.iter().zip([
        "message-send  Ready",
        "upload-name   Incompatible { reason: \"takes four arguments\" }",
        "typing        Ambiguous { count: 2 } for \"typing text\"",
        "telemetry     Missing { anchor: \"telemetry text\" }",
    ]) {
        assert_eq!(*line, expected);
    }
}

#[test]
fn gives_the_same_as_data() {
    let (ready, text) = check(&["--json"]);
    assert!(!ready);
    let answer: Value = serde_json::from_str(&text).expect("one JSON object");
    assert_eq!(answer["schema_version"], json!(1));
    let sites = answer["sites"].as_array().expect("a list");
    assert_eq!(sites.len(), 8);
    for (site, expected) in sites.iter().zip([
        json!({"site": "message-send", "state": "ready"}),
        json!({"site": "upload-name", "state": "incompatible", "reason": "takes four arguments"}),
        json!({"site": "typing", "state": "ambiguous", "anchor": "typing text", "count": 2}),
        json!({"site": "telemetry", "state": "missing", "anchor": "telemetry text"}),
    ]) {
        assert_eq!(*site, expected);
    }
}

#[test]
fn only_the_required_sites_decide() {
    assert!(check(&["--require", "message-send"]).0);
    assert!(!check(&["--require", "message-send,typing"]).0);
    assert!(!check(&["--require", "typing"]).0);
    let (_, text) = check(&["--require", "message-send"]);
    assert_eq!(text.lines().count(), 8, "the others are still shown");
}
