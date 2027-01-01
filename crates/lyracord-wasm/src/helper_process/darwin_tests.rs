//! What macOS has to do in its own way. The tests of Linux are in `lifetime_tests`.
use super::{Guard, Launch, Program, exchange, platform};
use crate::{SandboxError, built_helper, wire};
use rustix::{
    event::kqueue::{Event, EventFilter, EventFlags, ProcessEvents, kevent, kqueue},
    process::{Pid, Signal, kill_process},
};
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Command, Stdio},
    time::Duration,
};

const WALL: Duration = Duration::from_secs(15);

/// Starts the built helper, or the private copy that is used once its file was replaced.
fn helper(replaced: bool) -> Launch {
    let dir = tempfile::tempdir().unwrap();
    let installed = dir.path().canonicalize().unwrap().join("compiler");
    std::fs::copy(built_helper(), &installed).unwrap();
    let program = if replaced {
        let program = Program::open(&installed).unwrap();
        std::fs::remove_file(&installed).unwrap();
        std::fs::copy("/bin/sh", &installed).unwrap();
        program
    } else {
        Program::open(built_helper()).unwrap()
    };
    let mut launch = program.launch().unwrap();
    let has_copy = launch.unconfirmed.as_ref().unwrap().directory.is_some();
    assert_eq!(has_copy, replaced);
    launch.cmd.arg(std::process::id().to_string());
    launch
}

/// The private folders of this process that still exist.
fn copies(client: u32) -> usize {
    let prefix = format!("lyracord-helper-{client}-");
    std::fs::read_dir("/private/tmp")
        .unwrap()
        .filter(|one| {
            let name = one.as_ref().unwrap().file_name();
            name.to_str().is_some_and(|name| name.starts_with(&prefix))
        })
        .count()
}

/// Waits until a process is gone, whoever its parent is.
fn ended(pid: Pid) -> bool {
    let queue = kqueue().unwrap();
    let watch = Event::new(
        EventFilter::Proc {
            pid,
            flags: ProcessEvents::EXIT,
        },
        EventFlags::ADD | EventFlags::ONESHOT,
        std::ptr::null_mut(),
    );
    let mut events = Vec::with_capacity(1);
    // SAFETY: the filter watches a process, not a descriptor that could be closed.
    #[allow(unsafe_code)]
    let watching = unsafe {
        kevent(
            &queue,
            &[watch],
            rustix::buffer::spare_capacity(&mut events),
            Some(Duration::from_secs(10)),
        )
    };
    match watching {
        Ok(_) => !events.is_empty(),
        Err(rustix::io::Errno::SRCH) => true,
        Err(error) => panic!("{error}"),
    }
}

#[test]
fn a_program_with_another_identity_gets_no_input() {
    for replaced in [false, true] {
        let request = exchange(helper(replaced), &[], WALL, |_| {});
        assert_eq!(request.unwrap(), b"READY");
        let mut other = helper(replaced);
        other.unconfirmed.as_mut().unwrap().identity[0] ^= 1;
        assert!(matches!(
            exchange(other, &[], WALL, |_| {}),
            Err(SandboxError::HelperUnavailable)
        ));
    }
}

#[test]
fn memory_past_the_limit_is_stopped_and_known_as_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("stand-in");
    let source = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/standin.rs");
    let built = Command::new("rustc")
        .args(["-O", source, "-o"])
        .arg(&program)
        .status()
        .unwrap();
    assert!(built.success());
    let note = dir.path().join("note");
    let mut cmd = Command::new(program);
    cmd.arg("grow").arg(&note);
    assert!(matches!(
        exchange(cmd.into(), b"", WALL, |_| {}),
        Err(SandboxError::PreparationLimit)
    ));
    let reached = u64::from_le_bytes(std::fs::read(note).unwrap().try_into().unwrap());
    println!("limit {} MiB, reached {reached} MiB", wire::MEMORY >> 20);
    // The client looks every few milliseconds, so it always comes late; without the watch the
    // program would take 4 GiB.
    assert!((wire::MEMORY >> 20..4096).contains(&reached), "{reached}");
}

#[test]
#[ignore = "client fixture for a_killed_client_takes_its_helper_with_it"]
fn client_fixture() {
    let mut launch = helper(true);
    launch
        .cmd
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    platform::configure(&mut launch.cmd);
    let mut guard = Guard {
        child: launch.cmd.spawn().unwrap(),
        reaped: false,
    };
    let child = &mut guard.child;
    let mut line = vec![0; wire::BUILD.len()];
    child
        .stdout
        .as_mut()
        .unwrap()
        .read_exact(&mut line)
        .unwrap();
    assert_eq!(line, wire::BUILD.as_bytes());
    // Its copy stays on purpose, as when the client dies in the middle of a start.
    println!("READY_CHILD {}", child.id());
    std::io::stdout().flush().unwrap();
    std::io::stdin().read_exact(&mut [0]).unwrap();
}

#[test]
fn a_killed_client_takes_its_helper_with_it_and_the_next_removes_its_copy() {
    let mut client = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "helper_process::darwin_tests::client_fixture",
            "--nocapture",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let helper = BufReader::new(client.stdout.take().unwrap())
        .lines()
        .map(Result::unwrap)
        .find_map(|line| {
            let (_, pid) = line.split_once("READY_CHILD ")?;
            Pid::from_raw(pid.parse().unwrap())
        })
        .unwrap();
    kill_process(Pid::from_child(&client), Signal::KILL).unwrap();
    client.wait().unwrap();
    let is_gone = ended(helper);
    if !is_gone {
        kill_process(helper, Signal::KILL).unwrap();
    }
    assert!(is_gone, "the helper outlived its client");
    assert_eq!(copies(client.id()), 1);
    drop(Program::open(built_helper()).unwrap());
    assert_eq!(copies(client.id()), 0);
}
