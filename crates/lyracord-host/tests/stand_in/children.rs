//! What the processes get that the client starts.

use std::path::Path;

use crate::support::{Home, library};

#[test]
fn the_client_keeps_its_environment_and_others_do_not_get_lyracord() {
    let other = other_library();
    for (preload, rest) in [
        (library().display().to_string(), String::new()),
        (
            format!("{} {}", library().display(), other.display()),
            other.display().to_string(),
        ),
    ] {
        let home = Home::new();
        let mut client = home.start_with(&[("LD_PRELOAD", &preload)]);
        client.ask("library", "library true");
        // Every way in which the client starts programs, each with and without a change of its own.
        for way in [
            "spawn",
            "spawn-changed",
            "fork",
            "fork-changed",
            "posix-spawn",
        ] {
            let answer = format!("child preload=[{rest}] threads=1 errors=[]");
            client.ask(&format!("children {way}"), &answer);
            client.ask("preload", &format!("preload {preload}"));
        }
        // A program that does not start leaves everything as it was.
        client.ask("children missing", "missing");
        client.ask("preload", &format!("preload {preload}"));
        // The client's own programs, such as its crash handler, see what the client sees.
        client.ask("children package", &format!("preload {preload}"));
    }
}

#[test]
fn the_functions_keep_what_the_system_promises() {
    for preload in [
        library().display().to_string(),
        format!("{}:{}", library().display(), other_library().display()),
    ] {
        let home = Home::new();
        let mut client = home.start_with(&[("LD_PRELOAD", &preload)]);
        // Only one of the two searches for a name without a folder. The child checks the variable, and here
        // it has another library in it the second time.
        let is_left = if preload.contains(':') { 256 } else { 0 };
        client.ask("raw", &format!("raw names 2 0 {is_left}"));
        for _ in 0..2 {
            client.wait_for(&format!("raw own group true {is_left}"));
        }
        client.wait_for("raw no environment 0 0");
        client.wait_for("raw execvp -1 Some(2)");
    }
}

#[test]
fn a_child_without_a_program_of_its_own_ends_at_once() {
    let home = Home::new();
    let mut client = home.start();
    client.wait_until(&home, |home| home.plugin("clear-urls").0 == "disabled");
    client.ask("fork", "forked and ended quickly");
    assert_eq!(home.marker().run().unwrap().end(), None);
    client.ask("typing 5", "typing 60");
}

/// Any other library that every program can load.
fn other_library() -> &'static Path {
    [
        "/lib/x86_64-linux-gnu/libm.so.6",
        "/usr/lib/libm.so.6",
        "/lib64/libm.so.6",
    ]
    .into_iter()
    .map(Path::new)
    .find(|path| path.exists())
    .expect("the math library")
}
