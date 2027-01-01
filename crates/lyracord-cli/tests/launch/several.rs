//! More than one launch, and a client that starts itself again.

use std::fs;
use std::process::Command;
use std::time::{Duration, Instant};

use lyracord_core::recovery::{ProcessLock, Reason};

use crate::Installation;

#[test]
fn a_second_launch_is_handed_to_the_client_that_runs() {
    let installed = Installation::new();
    let mut first = installed.launch(&[]);
    // The constructor is done, so the marker stays as it is.
    first.wait_for("main");
    first.wait_until(&installed.home, |home| home.status()["healthy"] == false);
    let marker = installed.home.marker();

    // At once: the client may not be ready to take it.
    let mut second = installed.launch(&["discord://-/channels/1"]);
    assert_eq!(second.wait().code(), Some(125));
    let (lines, errors) = second.output();
    assert!(
        lines.is_empty() && errors.contains("Discord is still starting"),
        "{errors}"
    );

    started_long_ago(&installed);
    let mut second = installed.launch(&["discord://-/channels/1"]);
    second.ask("arguments", r#"arguments ["discord://-/channels/1"]"#);
    second.ask("typing 5", "typing 50");
    assert_eq!(second.end("exit 0").code(), Some(0));
    assert!(second.output().1.contains("Discord is already running"));
    for mode in ["--recovery", "--normal", "--vanilla"] {
        let mut second = installed.launch(&[mode]);
        assert_eq!(second.wait().code(), Some(125));
        let (lines, errors) = second.output();
        assert!(
            lines.is_empty() && errors.contains("quit it first"),
            "{errors}"
        );
    }
    assert_eq!(installed.home.marker(), marker);
    assert!(installed.home.path("status.json").exists());
    first.ask("typing 5", "typing 60");
}

#[test]
fn of_many_launches_at_once_one_starts_the_client() {
    for arguments in [&[][..], &["--vanilla"]] {
        let installed = Installation::new();
        let mut clients: Vec<_> = (0..5).map(|_| installed.launch(arguments)).collect();
        // The losers end by themselves; the winner answers.
        for client in &mut clients {
            client.say("typing 5");
        }
        let mut winners = 0;
        for client in &mut clients {
            if client.try_wait_for(if arguments.is_empty() {
                "typing 60"
            } else {
                "typing 50"
            }) {
                winners += 1;
                continue;
            }
            assert_eq!(client.wait().code(), Some(125));
            assert!(client.output().1.contains("Discord is"));
        }
        assert_eq!(winners, 1);
    }
}

#[test]
fn a_client_that_restarts_itself_keeps_lyracord_and_is_still_watched() {
    for way in ["helper", "in-place"] {
        let installed = Installation::new();
        let mut client = installed.launch(&[]);
        client.wait_for("main");
        client.say(&format!("restart {way}"));
        client.wait_for("main");
        client.ask("typing 5", "typing 60");
        // The crash of the second client reaches the launcher and counts as the first failed start.
        client.say("crash");
        assert_eq!(client.wait().code(), Some(139), "{way}");
        let mut client = installed.launch(&[]);
        client.ask("typing 5", "typing 60");
        client.say("crash");
        assert_eq!(client.wait().code(), Some(139), "{way}");
        let mut client = installed.launch(&[]);
        client.ask("library", "library false");
        assert_eq!(installed.recovery(), Some(Reason::FailedStarts), "{way}");
    }
}

#[test]
fn a_request_to_end_reaches_a_client_that_restarted_itself() {
    let installed = Installation::new();
    let mut client = installed.launch(&[]);
    client.wait_for("main");
    client.say("restart helper");
    client.wait_for("main");
    client.ask("typing 5", "typing 60");
    // The launcher has noticed the new one when it is the one that it names.
    let named = || fs::read_to_string(installed.home.path("launch.lock")).unwrap();
    let running = installed.home.marker().run().unwrap().pid().to_string();
    let started = Instant::now();
    while named().split(' ').next() != Some(&running) {
        assert!(started.elapsed() < Duration::from_secs(60), "never named");
        std::thread::yield_now();
    }
    let kill = Command::new("kill").arg(client.pid().to_string()).status();
    assert!(kill.unwrap().success());
    assert_eq!(client.wait().code(), Some(128 + 15));
}

#[test]
fn other_programs_of_the_client_do_not_keep_the_launcher() {
    let installed = Installation::new();
    let mut client = installed.launch(&[]);
    client.ask("background", "background");
    assert!(client.end("exit 0").success());
}

/// Lets the client look as if it had started together with the computer.
pub fn started_long_ago(installed: &Installation) {
    let lock = installed.home.path("launch.lock");
    let started = Instant::now();
    // The launcher names the client right after its start, also one without Lyracord.
    let pid = loop {
        let named = fs::read_to_string(&lock).unwrap();
        if let Some((pid, _)) = named.split_once(' ') {
            break pid.to_owned();
        }
        assert!(started.elapsed() < Duration::from_secs(60), "never named");
        std::thread::yield_now();
    };
    fs::write(lock, format!("{pid} 0")).unwrap();
}

#[test]
fn a_launcher_that_neither_starts_nor_ends_does_not_block_others_for_ever() {
    let installed = Installation::new();
    let _hanging = ProcessLock::launch(&installed.home.path(""))
        .unwrap()
        .unwrap();
    let told = installed.refused();
    assert!(told.contains("another `lyracord launch`"), "{told}");
}
