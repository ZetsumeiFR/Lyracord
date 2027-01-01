//! The marker in real processes. Its rules are in `lyracord_core::recovery`, tested there one by one;
//! here the client is ended at each point.

use lyracord_api::SiteId;
use lyracord_core::recovery::{Reason, Stage};

use crate::files::want;
use crate::support::Home;

const HEALTHY: (&str, &str) = ("STAND_IN_HEALTHY_MS", "0");

/// The state that the next start will find, without starting it.
fn next(home: &Home) -> (Option<Reason>, Vec<SiteId>) {
    let mut state = home.marker();
    let written = std::fs::read(home.path("recovery.json")).unwrap();
    let written: serde_json::Value = serde_json::from_slice(&written).unwrap();
    // With the same versions as the last start.
    let last = written["versions"].as_array().unwrap().last().unwrap();
    let versions = serde_json::from_value(last.clone()).unwrap();
    state.settle(&versions, &lyracord_core::recovery::boot_id());
    let off = SiteId::ALL.into_iter().filter(|site| state.is_off(*site));
    (state.recovery(), off.collect())
}

/// Ends the client twice at a point, each time in a new process.
fn twice(point: &str, action: &str) -> (Option<Reason>, Vec<SiteId>) {
    let home = Home::new();
    for _ in 0..2 {
        let stop = format!("{point}={action}");
        let mut client = home.start_with(&[("STAND_IN_STOP", &stop), HEALTHY]);
        if point.starts_with("first-call") {
            client.say("typing 5");
        }
        let status = if action == "hold" {
            client.wait_for(&format!("reached {point}"));
            client.kill()
        } else {
            client.wait()
        };
        home.note_end(&client, status);
        // A site that is off does not stop the client there any more.
        if next(&home).1 == [SiteId::Typing] {
            break;
        }
    }
    next(&home)
}

#[test]
fn an_end_at_any_point_of_the_constructor_is_understood() {
    for action in ["hold", "abort"] {
        for point in ["marked", "resolved", "installed", "started", "left"] {
            assert_eq!(
                twice(point, action),
                (Some(Reason::FailedStarts), vec![]),
                "{action} at {point}"
            );
        }
        for point in ["installing typing", "first-call typing"] {
            assert_eq!(
                twice(point, action),
                (None, vec![SiteId::Typing]),
                "{action} at {point}"
            );
        }
    }
}

#[test]
fn a_kill_counts_until_the_client_is_healthy() {
    for point in ["left", "applied", "reported"] {
        let home = Home::new();
        for _ in 0..2 {
            assert_eq!(next_if_any(&home), None, "{point}");
            // Without the switch for the time, the client is not healthy before the kill.
            let mut client = home.start();
            client.wait_for(&format!("reached {point}"));
            let status = client.kill();
            home.note_end(&client, status);
        }
        assert_eq!(next(&home), (Some(Reason::FailedStarts), vec![]), "{point}");
    }
    let home = Home::new();
    for _ in 0..4 {
        let mut client = home.start_with(&[HEALTHY]);
        client.wait_for("reached healthy");
        let status = client.kill();
        home.note_end(&client, status);
    }
    assert_eq!(next(&home), (None, vec![]));
}

#[test]
fn the_marker_leaves_loading_only_at_the_end_of_the_constructor() {
    for (point, stage) in [
        ("marked", Stage::Loading),
        ("installed", Stage::Loading),
        ("started", Stage::Loading),
        ("left", Stage::Starting),
    ] {
        let home = Home::new();
        let stop = format!("{point}=hold");
        let mut client = home.start_with(&[("STAND_IN_STOP", &stop), HEALTHY]);
        client.wait_for(&format!("reached {point}"));
        assert_eq!(home.marker().run().unwrap().stage(), stage, "{point}");
    }
    // Lyracord's own thread runs before the constructor is done. It must not take a constructor that wakes up
    // now and then for an event loop, in any of its rounds.
    let home = Home::new();
    let mut client = home.start_with(&[("STAND_IN_STOP", "started=doze"), HEALTHY]);
    for (wanted, state) in [(true, "enabled"), (false, "disabled"), (true, "enabled")] {
        want(&home, "silent-typing", wanted);
        client.wait_until(&home, |home| home.plugin("silent-typing").0 == state);
    }
    assert_eq!(home.marker().run().unwrap().stage(), Stage::Loading);
    // A panic ends the constructor too.
    let home = Home::new();
    let mut client = home.start_with(&[("STAND_IN_STOP", "resolved=panic")]);
    client.wait_for("main");
    assert_eq!(home.marker().run().unwrap().stage(), Stage::Starting);
}

#[test]
fn only_the_site_that_crashed_is_off_at_the_next_start() {
    for point in ["installing typing", "first-call typing"] {
        let home = Home::new();
        let mut client = home.start_with(&[("STAND_IN_STOP", &format!("{point}=abort"))]);
        if point.starts_with("first-call") {
            client.say("typing 5");
        }
        let status = client.wait();
        home.note_end(&client, status);

        let mut client = home.start();
        client.ask("typing 5", "typing 50");
        client.ask("ui 0", "ui 7");
        client.wait_until(&home, |home| home.site("typing").0 == "off");
        let reason = home.site("typing").1;
        assert!(reason.contains("crashed while this site"), "{reason}");
        assert_eq!(home.site("ui").0, "active");
        assert_eq!(home.status()["recovery"], serde_json::Value::Null);
        // It stays off after a good start.
        let status = client.end("exit 0");
        home.note_end(&client, status);
        let mut client = home.start();
        client.ask("typing 5", "typing 50");
    }
}

#[test]
fn the_third_start_after_two_failed_ones_is_usable_and_recovery_ends() {
    let home = Home::new();
    for _ in 0..2 {
        let mut client = home.start();
        client.wait_for("main");
        let status = client.end("crash");
        home.note_end(&client, status);
    }
    let settings = lyracord_core::settings::SettingsStore::new(home.path(""));
    let saved = settings
        .update(|edit| {
            edit.set_wanted(&"clear-urls".parse().unwrap(), true);
            Ok(())
        })
        .unwrap();
    // Crashes during the recovery do not matter.
    for end in ["crash", "exit 0"] {
        let mut client = home.start();
        client.ask("typing 5", "typing 50");
        client.ask("ui 0", "ui 0");
        let status = client.end(end);
        home.note_end(&client, status);
        let status = home.status();
        assert_eq!(status["recovery"], Reason::FailedStarts.to_string());
        assert_eq!(status["plugins"], serde_json::json!([]));
        for site in status["sites"].as_array().unwrap() {
            assert_eq!(site["state"], "off");
        }
    }
    assert_eq!(settings.load().unwrap().settings, saved.settings, "kept");

    // `lyracord launch --normal` ends it.
    let before = home.marker();
    home.recovery().change(|state| state.reset()).unwrap();
    let mut client = home.start();
    client.ask("typing 5", "typing 60");
    client.end("exit 0");

    // And so does another version.
    home.recovery().change(|state| *state = before).unwrap();
    home.add_build([2, 0, 2], 2);
    let program = home.path("phoenix/linux-x64/2.0.2/files/bin/discord-phoenix");
    let mut client = home.start_program(&program, &[]);
    client.ask("typing 5", "typing 60");
}

#[test]
fn three_crashes_of_a_healthy_client_start_the_recovery() {
    let home = Home::new();
    for round in 0..3 {
        assert_eq!(next_if_any(&home), None, "before crash {round}");
        let mut client = home.start_with(&[HEALTHY]);
        client.wait_for("reached healthy");
        let status = client.end("crash");
        home.note_end(&client, status);
    }
    assert_eq!(next(&home), (Some(Reason::Crashes), vec![]));
}

fn next_if_any(home: &Home) -> Option<Reason> {
    home.path("recovery.json")
        .exists()
        .then(|| next(home).0)
        .flatten()
}

#[test]
fn a_clean_end_is_noted_from_inside() {
    let home = Home::new();
    let mut client = home.start_with(&[HEALTHY]);
    client.wait_for("reached healthy");
    client.ask("typing 5", "typing 60");
    let marker = home.marker();
    let run = marker.run().unwrap();
    assert_eq!((run.stage(), run.end()), (Stage::Healthy, None));
    assert_eq!(run.named().count(), 0, "the first call is over");
    assert!(client.end("exit 0").success());
    assert!(home.marker().run().unwrap().end().is_some());
    assert_eq!(home.status()["state"], "ended");
}
