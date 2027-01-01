//! Libraries that the client must not get, and those that it gets in another way.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::Installation;
use crate::support::Client;

/// Where a start can break, with what the client is told to do there, and how many starts that takes.
const BREAKS: [(&str, &str, u32); 8] = [
    ("entered=abort", "", 2),
    ("marked=abort", "", 2),
    ("resolved=abort", "", 2),
    ("installed=abort", "", 2),
    ("started=abort", "", 2),
    ("left=abort", "", 2),
    ("", "main", 2),
    ("", "reached healthy", 3),
];

#[test]
fn without_a_usable_library_the_client_starts_and_the_user_is_told() {
    type Spoil = fn(&Path);
    let spoil: [(&str, Spoil); 5] = [
        ("missing", |path| fs::remove_file(path).unwrap()),
        ("empty", |path| fs::write(path, "").unwrap()),
        ("text", |path| fs::write(path, "no library").unwrap()),
        ("cut", |path| {
            let whole = fs::read(path).unwrap();
            // Into the code: behind it there is only what a debugger needs.
            fs::write(path, &whole[..whole.len() / 20]).unwrap();
        }),
        ("a folder", |path| {
            fs::remove_file(path).unwrap();
            fs::create_dir(path).unwrap();
        }),
    ];
    for (name, spoil) in spoil {
        let installed = Installation::new();
        spoil(&installed.home.path("lib/liblyracord.so"));
        for (arguments, is_told) in [
            (&[][..], true),
            (&["--normal"], true),
            (&["--recovery"], false),
            (&["--vanilla"], false),
        ] {
            let mut client = installed.launch(arguments);
            client.ask("library", "library false");
            client.ask("typing 5", "typing 50");
            client.ask("preload", "preload ");
            assert!(client.end("exit 0").success());
            let (_, errors) = client.output();
            let told = errors.contains("The library of Lyracord cannot be used");
            assert_eq!(told, is_told, "{name} {arguments:?}: {errors}");
            assert!(
                !errors.contains("ERROR: ld.so"),
                "the client tried it: {errors}"
            );
        }
    }
}

#[test]
fn a_path_that_the_variable_cannot_hold_is_reached_through_a_link() {
    for folder in ["with a space", "with:colon", "with$ORIGIN"] {
        let installed = Installation::new();
        let moved = installed.home.path(folder);
        fs::create_dir(&moved).unwrap();
        for part in ["bin", "lib"] {
            fs::rename(installed.home.path(part), moved.join(part)).unwrap();
        }
        let runtime = installed.home.path("runtime");
        fs::create_dir(&runtime).unwrap();
        let launch = |runtime: &Path| {
            let mut command = installed.command(&[]);
            let mut moved_command = Command::new(moved.join("bin/lyracord"));
            moved_command.args(command.get_args());
            for (name, value) in command.get_envs() {
                match value {
                    Some(value) => moved_command.env(name, value),
                    None => moved_command.env_remove(name),
                };
            }
            moved_command.env("XDG_RUNTIME_DIR", runtime);
            command = moved_command;
            Client::start(command)
        };
        for _ in 0..2 {
            let mut client = launch(&runtime);
            client.ask("typing 5", "typing 60");
            let link = runtime.join("lyracord/liblyracord.so");
            client.ask("preload", &format!("preload {}", link.display()));
            assert!(client.end("exit 0").success());
        }
        // No folder that the variable could hold: the client alone, and a word about it.
        let mut client = launch(&moved);
        client.ask("library", "library false");
        assert!(client.end("exit 0").success());
        assert!(
            client
                .output()
                .1
                .contains("a space, a colon or a dollar sign")
        );
    }
}

#[test]
fn a_library_of_another_version_that_breaks_ends_in_recovery() {
    for (stop, line, expected) in BREAKS {
        let installed = Installation::new();
        let launch = || {
            let mut command = installed.command(&[]);
            command
                .env("STAND_IN_VERSION", "0.2.0")
                .env("STAND_IN_STOP", stop);
            if line == "reached healthy" {
                command.env("STAND_IN_HEALTHY_MS", "0");
            }
            Client::start(command)
        };
        for _ in 0..expected {
            let mut client = launch();
            if !line.is_empty() {
                client.wait_for(line);
                client.say("crash");
            }
            assert!(!client.wait().success());
        }
        let mut client = launch();
        client.ask("library", "library false");
        assert!(installed.recovery().is_some(), "{stop}{line}");
    }
}

#[test]
fn a_library_of_another_build_is_refused() {
    let sources = lyracord_build::MARK.split_once('+').unwrap().1;
    for (from, to, reason) in [
        (
            ":0.1.0+",
            ":0.2.0+",
            "it belongs to Lyracord 0.2.0, and this is 0.1.0",
        ),
        (
            sources,
            "0000000000000000;",
            "it belongs to another build of Lyracord 0.1.0",
        ),
        (
            "lyracord-build:",
            "lyracord_build:",
            "it does not say to which build of Lyracord it belongs",
        ),
    ] {
        let installed = Installation::new();
        let status = Command::new("sed")
            .env("LC_ALL", "C")
            .args(["-i", &format!("s/{from}/{to}/g")])
            .arg(installed.home.path("lib/liblyracord.so"))
            .status();
        assert!(status.unwrap().success());
        for (stop, _, _) in BREAKS {
            let mut client = installed.launch_with("STAND_IN_STOP", stop);
            client.ask("library", "library false");
            client.ask("typing 5", "typing 50");
            assert!(client.end("exit 0").success());
            let (_, errors) = client.output();
            assert!(errors.contains(reason), "{errors}");
        }
        assert_eq!(installed.recovery(), None);
    }
}

#[test]
fn a_library_that_never_finishes_loading_stops_nothing() {
    let installed = Installation::new();
    let mut client = installed.launch_with("STAND_IN_ENDLESS", "1");
    client.ask("library", "library false");
    assert!(client.end("exit 0").success());
    let (_, errors) = client.output();
    assert!(errors.contains("it did not finish loading"), "{errors}");
}
