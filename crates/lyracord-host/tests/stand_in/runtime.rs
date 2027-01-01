//! What sites share, in a client with an allocator, an event loop and a list of changes of its own.

use serde_json::{Value, json};

use crate::support::Home;

fn shared(home: &Home) -> Vec<(String, String, String)> {
    let status = home.status();
    let text = |entry: &Value, key: &str| entry[key].as_str().unwrap_or_default().to_owned();
    let entries = status["shared"].as_array().unwrap().iter();
    entries
        .map(|entry| {
            (
                text(entry, "name"),
                text(entry, "state"),
                text(entry, "reason"),
            )
        })
        .collect()
}

fn has_state(home: &Home, state: &str) -> bool {
    home.status()["self_test"]["state"] == state
}

#[test]
fn memory_work_and_frames_reach_the_client() {
    let home = Home::new();
    let mut client = home.start_with(&[("STAND_IN_SELF_TEST", "1")]);
    client.wait_until(&home, |home| has_state(home, "waiting"));
    client.ask("dispatcher", "dispatcher");
    client.wait_until(&home, |home| {
        let state = &home.status()["self_test"]["state"];
        *state != "waiting" && *state != "running"
    });
    let status = home.status();
    let result = &status["self_test"];
    assert_eq!(result["reason"], Value::Null);
    assert_eq!(result["state"], "passed");
    assert_eq!(result["values"], 10_000);
    assert_eq!(result["closures"], 1_000);
    assert_eq!(result["frame"], "asked");
    assert_eq!(status["panics"]["count"], 0);
    let active = |name: &str| (name.to_owned(), "active".to_owned(), String::new());
    assert_eq!(
        shared(&home),
        ["allocator", "interface-thread", "frame"].map(active)
    );
    // All memory came back, and one request gave one refresh.
    client.ask("interface", "0 bytes in use, 1 refreshes");
    assert_eq!(client.end("exit 0").code(), Some(0));
}

#[test]
fn the_client_can_end_while_work_waits() {
    let home = Home::new();
    let mut client = home.start_with(&[("STAND_IN_SELF_TEST", "waiting")]);
    client.ask("dispatcher", "dispatcher");
    client.wait_until(&home, |home| has_state(home, "passed"));
    assert_eq!(home.status()["self_test"]["waiting"], 20);
    // Its own work still gets its turn between ours.
    client.ask("typing 1", "typing 20");
    assert_eq!(client.end("exit 0").code(), Some(0));
    assert_eq!(home.status()["panics"]["count"], 0);
}

#[test]
fn without_the_frame_anchor_the_next_frame_counts() {
    let home = Home::new();
    let switches = [("STAND_IN_SELF_TEST", "1"), ("STAND_IN_MISSING", "frame")];
    let mut client = home.start_with(&switches);
    client.ask("dispatcher", "dispatcher");
    client.wait_until(&home, |home| has_state(home, "passed"));
    assert_eq!(home.status()["self_test"]["frame"], "next");
    assert_eq!(shared(&home)[2].1, "missing");
    client.ask("interface", "0 bytes in use, 0 refreshes");
}

#[test]
fn without_the_allocator_the_client_works_and_the_reason_is_named() {
    let home = Home::new();
    let switches = [
        ("STAND_IN_SELF_TEST", "1"),
        ("STAND_IN_MISSING", "allocator"),
    ];
    let mut client = home.start_with(&switches);
    client.ask("dispatcher", "dispatcher");
    client.wait_until(&home, |home| has_state(home, "failed"));
    assert_eq!(
        home.status()["self_test"]["reason"],
        "memory: the client's allocator was not found"
    );
    client.ask("typing 1", "typing 20");
    client.ask("interface", "0 bytes in use, 0 refreshes");
}

/// The first start of a build fills what the launcher could not; what was not found is kept too.
#[test]
fn a_second_start_searches_nothing_that_is_shared() {
    let home = Home::new();
    for is_first in [true, false] {
        let mut client = home.start();
        client.wait_until(&home, |home| home.status()["start"]["total_ms"].is_f64());
        assert_eq!(
            home.status()["start"]["searched"]["shared"],
            json!(is_first)
        );
        assert_eq!(client.end("exit 0").code(), Some(0));
    }
}

#[test]
fn nothing_is_touched_in_recovery() {
    let home = Home::new();
    for _ in 0..2 {
        let mut client = home.start();
        client.wait_until(&home, |home| home.status()["start"]["total_ms"].is_f64());
        client.say("crash");
        let end = client.wait();
        home.note_end(&client, end);
    }
    let mut client = home.start_with(&[("STAND_IN_SELF_TEST", "1")]);
    client.wait_for("reached left");
    assert!(!home.status()["recovery"].is_null());
    for (name, state, reason) in shared(&home) {
        assert_eq!(state, "off", "{name}");
        assert!(reason.starts_with("recovery: "), "{reason}");
    }
    client.ask("dispatcher", "dispatcher");
    client.ask("interface", "0 bytes in use, 0 refreshes");
}
