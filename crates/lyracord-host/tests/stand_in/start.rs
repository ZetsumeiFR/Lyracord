//! Who gets Lyracord, in which order it starts, and what a hooked function does.

use std::fs;
use std::os::unix::fs::symlink;
use std::time::{Duration, Instant};

use crate::support::{Home, copy_program, library};

const POINTS: [&str; 9] = [
    "reached entered",
    "reached marked",
    "reached resolved",
    "reached installing typing",
    "reached installing telemetry",
    "reached installing ui",
    "reached installed",
    "reached left",
    "main",
];

#[test]
fn everything_happens_in_order_before_the_program_itself() {
    let home = Home::new();
    let before = home.tree("phoenix");
    let mut client = home.start();
    client.wait_for("main");
    // Two threads report these.
    client.wait_until(&home, |home| {
        home.plugin("clear-urls").0 == "disabled"
            && home.status()["third_party"] == "none is installed"
    });
    let status = home.status();
    assert_eq!(status["start"]["threads"], 1);
    assert_eq!(status["pid"], client.pid());
    assert_eq!(status["state"], "running");
    assert_eq!(status["phoenix"]["version"], "2.0.1");
    for (site, state, reason) in [
        ("message-send", "missing", "a text nobody wrote"),
        ("upload-name", "ambiguous", "the common text"),
        ("typing", "active", ""),
        ("ui", "active", ""),
        ("palette", "inactive", ""),
        ("image-viewer", "incompatible", "made up"),
        ("code-block", "missing", "not implemented"),
    ] {
        assert_eq!(
            home.site(site),
            (state.to_owned(), reason.to_owned()),
            "{site}"
        );
    }
    let (state, reason) = home.site("telemetry");
    assert_eq!(state, "refused");
    assert!(reason.contains("inside the replaced bytes"), "{reason}");

    client.ask("typing 5", "typing 60");
    client.ask("ui 0", "ui 7");
    client.ask("ui 2", "ui 200");
    client.ask("palette 2", "palette 2000");
    client.ask("telemetry", "telemetry");
    client.wait_until(&home, |home| home.status()["sites"][4]["hits"] == 2);
    assert_eq!(home.status()["sites"][2]["hits"], 1);

    assert!(client.end("exit 0").success());
    let (lines, errors) = client.output();
    assert_eq!(errors, "");
    let order: Vec<_> = lines
        .iter()
        .filter(|line| POINTS.contains(&line.as_str()))
        .collect();
    assert_eq!(order, POINTS);
    assert_eq!(
        home.tree("phoenix"),
        before,
        "no file of the client changed"
    );
}

#[test]
fn only_the_managed_client_gets_lyracord() {
    let home = Home::new();
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("discord-phoenix");
    copy_program(&home.client(), &copy);
    // The same bytes under the same name, a helper of the client, and a build the store does not use.
    let unknown = home.path("phoenix/linux-x64/9.9.9/files/bin/discord-phoenix");
    fs::create_dir_all(unknown.parent().unwrap()).unwrap();
    copy_program(&home.client(), &unknown);
    let helper = home.path("phoenix/linux-x64/2.0.1/files/lib/helper");
    let before = home.tree("");
    for program in [&copy, &helper, &unknown] {
        let mut client = home.start_program(program, &[]);
        client.ask("typing 5", "typing 50");
        client.ask(
            "children spawn",
            &format!(
                "child preload=[{}] threads=1 errors=[]",
                library().display()
            ),
        );
        assert!(client.end("exit 0").success());
        let (lines, errors) = client.output();
        assert_eq!(errors, "");
        assert!(
            !lines.iter().any(|line| line.starts_with("reached")),
            "{lines:?}"
        );
    }
    assert_eq!(home.tree(""), before, "nothing was written");

    // Called by another name it is still the same file.
    let link = elsewhere.path().join("link");
    symlink(home.client(), &link).unwrap();
    let mut client = home.start_program(&link, &[]);
    client.wait_for("main");
    client.ask("typing 5", "typing 60");
}

#[test]
fn no_thread_of_lyracord_takes_a_signal_for_the_client() {
    let home = Home::new();
    let mut client = home.start();
    client.wait_until(&home, |home| home.plugin("clear-urls").0 == "disabled");
    let mut seen = 0;
    for thread in fs::read_dir(format!("/proc/{}/task", client.pid())).unwrap() {
        let thread = thread.unwrap().path();
        if !fs::read_to_string(thread.join("comm"))
            .unwrap()
            .starts_with("lyracord")
        {
            continue;
        }
        seen += 1;
        let blocked = || {
            let status = fs::read_to_string(thread.join("status")).unwrap();
            let mask = status.lines().find_map(|line| line.strip_prefix("SigBlk:"));
            u64::from_str_radix(mask.unwrap().trim(), 16).unwrap()
        };
        let has = |mask: u64, signal: i32| mask >> (signal - 1) & 1 == 1;
        // The C library blocks everything until a new thread has come to its first instruction.
        let started = Instant::now();
        while has(blocked(), libc::SIGSEGV) && started.elapsed() < Duration::from_secs(60) {
            std::thread::yield_now();
        }
        let is_blocked = |signal| has(blocked(), signal);
        for signal in [
            libc::SIGTERM,
            libc::SIGINT,
            libc::SIGHUP,
            libc::SIGCHLD,
            libc::SIGUSR1,
        ] {
            assert!(is_blocked(signal), "{signal}");
        }
        // A fault of ours stays visible to the client's crash handler.
        for signal in [libc::SIGSEGV, libc::SIGABRT, libc::SIGBUS] {
            assert!(!is_blocked(signal), "{signal}");
        }
    }
    assert!(seen >= 2, "{seen} threads");
}

#[test]
fn a_panic_reaches_neither_the_client_nor_any_output() {
    let home = Home::new();
    let mut client = home.start();
    client.wait_for("main");
    client.ask("typing 5", "typing 60");
    client.ask("typing 13", "typing 130");
    client.ask("typing 5", "typing 50");
    client.ask("ui 0", "ui 7");
    client.wait_until(&home, |home| home.site("typing").0 == "off");
    assert_eq!(
        home.site("typing").1,
        "Lyracord's code for this site failed"
    );
    assert_eq!(home.status()["panics"]["count"], 1);
    assert!(client.end("exit 0").success());
    let (lines, errors) = client.output();
    assert_eq!(errors, "");
    for text in [
        lines.join("\n"),
        read(&home, "status.json"),
        read(&home, "logs/lyracord.log"),
    ] {
        assert!(!text.contains("private"), "{text}");
    }
}

fn read(home: &Home, name: &str) -> String {
    fs::read_to_string(home.path(name)).unwrap()
}

#[test]
fn a_panic_in_the_constructor_leaves_a_working_client() {
    for point in ["entered", "marked", "resolved", "installed", "left"] {
        let home = Home::new();
        let mut client = home.start_with(&[("STAND_IN_STOP", &format!("{point}=panic"))]);
        client.wait_for("main");
        client.ask("palette 2", "palette 2000");
        assert!(client.end("exit 0").success(), "{point}");
        let (lines, errors) = client.output();
        assert_eq!(errors, "", "{point}");
        assert!(!lines.join("\n").contains("private"));
    }
}

#[test]
fn nothing_is_hooked_beside_another_thread() {
    let home = Home::new();
    let mut client = home.start_with(&[("STAND_IN_THREAD", "1")]);
    client.ask("typing 5", "typing 50");
    client.wait_until(&home, |home| home.site("typing").0 == "off");
    assert_eq!(
        home.site("typing").1,
        "another thread already runs in the client"
    );
}

#[test]
fn a_second_client_leaves_the_first_one_alone() {
    let home = Home::new();
    let mut first = home.start();
    // The constructor is done, so the marker stays as it is.
    first.wait_for("main");
    first.wait_until(&home, |home| home.plugin("clear-urls").0 == "disabled");
    let marker = home.marker();
    let mut second = home.start();
    second.ask("typing 5", "typing 50");
    second.end("crash");
    assert_eq!(home.marker(), marker);
    assert_eq!(home.status()["pid"], first.pid());
    first.ask("typing 5", "typing 60");
}

#[test]
fn two_starts_at_once_give_one_lyracord() {
    let home = Home::new();
    let mut clients = [home.start(), home.start()];
    let answers = clients.each_mut().map(|client| {
        client.wait_for("main");
        client.say("typing 5");
        client.say("exit 0");
        client.wait();
        let (lines, _) = client.output();
        lines.iter().any(|line| line == "typing 60")
    });
    // The second one may also start after the first has ended.
    assert!(answers.contains(&true), "{answers:?}");
}
