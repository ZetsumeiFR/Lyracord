//! When the client starts without Lyracord: after failed starts, on request, and when its marker cannot
//! be used.

use std::fs;
use std::process::Command;

use lyracord_core::recovery::Reason;

use crate::Installation;

#[test]
fn a_data_folder_that_cannot_be_written_gives_the_client_alone() {
    let installed = Installation::new();
    fs::create_dir(installed.home.path("recovery.json")).unwrap();
    let mut client = installed.launch(&[]);
    client.ask("library", "library false");
    assert!(client.end("exit 0").success());
    let (_, errors) = client.output();
    assert!(
        errors.contains("Lyracord cannot use its marker"),
        "{errors}"
    );
    // The user's request for a new chance repairs it.
    let mut client = installed.launch(&["--normal"]);
    client.ask("typing 5", "typing 60");
}

#[test]
fn after_two_failed_starts_the_third_one_is_usable_and_says_why() {
    // Once in the client's own code, and once before the library can write its marker.
    for stop in ["", "entered=abort"] {
        let installed = Installation::new();
        for _ in 0..2 {
            let mut client = installed.launch_with("STAND_IN_STOP", stop);
            if stop.is_empty() {
                client.wait_for("main");
                client.say("crash");
            }
            let code = client.wait().code();
            assert_eq!(code, Some(if stop.is_empty() { 139 } else { 134 }));
        }
        let mut client = installed.launch_with("STAND_IN_STOP", stop);
        client.ask("library", "library false");
        assert!(
            !installed.home.path("status.json").exists(),
            "it was about another client"
        );
        client.ask("typing 5", "typing 50");
        assert_eq!(installed.recovery(), Some(Reason::FailedStarts));
        assert!(client.end("exit 0").success());
        let (_, errors) = client.output();
        for part in [
            "Discord starts without Lyracord",
            "ended twice in a row before it had run well for 30 seconds",
            "crashed, was killed, or the session ended",
            "To turn it on again, quit Discord and run `lyracord launch --normal`",
            "lyracord doctor",
        ] {
            assert!(errors.contains(part), "{errors}");
        }

        let mut client = installed.launch(&["--normal"]);
        client.ask("typing 5", "typing 60");
        assert!(client.end("exit 0").success());
        assert_eq!(installed.recovery(), None);
    }
}

#[test]
fn a_start_that_hangs_ends_in_recovery() {
    // In the constructor, after it, and in the client's own code before it is healthy.
    for stop in ["started", "left", "main"] {
        let installed = Installation::new();
        for _ in 0..2 {
            let mut client = installed.launch_with("STAND_IN_STOP", &format!("{stop}=hold"));
            client.wait_for(&if stop == "main" {
                stop.to_owned()
            } else {
                format!("reached {stop}")
            });
            // The user kills the client, not the launcher.
            let hanging = installed.home.marker().run().unwrap().pid();
            let kill = Command::new("kill")
                .args(["-9", &hanging.to_string()])
                .status();
            assert!(kill.unwrap().success());
            assert_eq!(client.wait().code(), Some(128 + 9), "{stop}");
        }
        let mut client = installed.launch_with("STAND_IN_STOP", &format!("{stop}=hold"));
        client.ask("library", "library false");
        client.ask("typing 5", "typing 50");
        assert_eq!(installed.recovery(), Some(Reason::FailedStarts), "{stop}");
    }
}

#[test]
fn recovery_on_request_lasts_until_normal() {
    let installed = Installation::new();
    for arguments in [&["--recovery"][..], &[]] {
        let mut client = installed.launch(arguments);
        client.ask("library", "library false");
        assert!(client.end("exit 0").success());
    }
    assert_eq!(installed.recovery(), Some(Reason::Asked));
    let mut client = installed.launch(&["--normal"]);
    client.ask("library", "library true");
}
