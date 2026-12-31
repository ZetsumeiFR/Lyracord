use super::{exchange, platform};
use crate::SandboxError;
use std::{
    io::{BufRead, BufReader, Read, Write},
    process::{Command, Stdio},
    time::Duration,
};

/// A separate native stand-in, not allowed anywhere near artifact loading.
fn stand_in(dir: &std::path::Path) -> std::path::PathBuf {
    let exe = dir.join("stand-in");
    let built = Command::new("rustc")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/standin.rs"
        ))
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "{}",
        String::from_utf8_lossy(&built.stderr)
    );
    exe
}

#[test]
fn address_space_limit_refuses_an_oversized_reservation() {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = Command::new(stand_in(dir.path()));
    cmd.arg("reserve");
    assert!(matches!(
        exchange(cmd.into(), b"", Duration::from_secs(3), |_| {}),
        Err(SandboxError::PreparationLimit)
    ));
}

#[test]
fn expired_wall_deadline_kills_and_reaps_the_specific_child() {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::process::{Pid, PidfdFlags, WaitOptions, pidfd_open, waitpid};
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = Command::new(stand_in(dir.path()));
    cmd.arg("hang");
    let mut identity = None;
    let result = exchange(cmd.into(), b"", Duration::from_millis(250), |pid| {
        let pid = Pid::from_raw(pid as i32).unwrap();
        identity = Some((pid, pidfd_open(pid, PidfdFlags::empty()).unwrap()));
    });
    assert!(matches!(result, Err(SandboxError::PreparationInterrupted)));
    let (pid, fd) = identity.unwrap();
    assert_eq!(
        poll(
            &mut [PollFd::new(&fd, PollFlags::IN)],
            Some(&Timespec {
                tv_sec: 0,
                tv_nsec: 0
            })
        )
        .unwrap(),
        1
    );
    assert!(matches!(
        waitpid(Some(pid), WaitOptions::NOHANG),
        Err(rustix::io::Errno::CHILD)
    ));
}

#[test]
#[ignore = "abrupt-parent-exit fixture for parent_death_terminates_a_running_helper"]
fn parent_fixture() {
    let mut cmd = Command::new(std::env::var_os("LYRACORD_STAND_IN").unwrap());
    cmd.arg("park")
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    platform::configure(&mut cmd);
    let mut child = cmd.spawn().unwrap();
    let mut ready = [0];
    child.stdout.take().unwrap().read_exact(&mut ready).unwrap();
    assert_eq!(ready, [1]);
    println!("READY_CHILD {}", child.id());
    std::io::stdout().flush().unwrap();
    std::io::stdin().read_exact(&mut ready).unwrap();
    std::process::exit(0); // no Drop handlers
}

#[test]
fn parent_death_terminates_a_running_helper() {
    use rustix::{
        event::{PollFd, PollFlags, Timespec, poll},
        process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal},
    };
    let dir = tempfile::tempdir().unwrap();
    let mut parent = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "helper_process::lifetime_tests::parent_fixture",
            "--nocapture",
        ])
        .env("LYRACORD_STAND_IN", stand_in(dir.path()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = BufReader::new(parent.stdout.take().unwrap())
        .lines()
        .map(Result::unwrap)
        .find_map(|s| {
            s.strip_prefix("READY_CHILD ")
                .and_then(|s| s.parse::<i32>().ok())
        })
        .unwrap();
    let fd = pidfd_open(Pid::from_raw(pid).unwrap(), PidfdFlags::empty()).unwrap();
    parent.stdin.take().unwrap().write_all(&[1]).unwrap();
    assert!(parent.wait().unwrap().success());
    let ended = poll(
        &mut [PollFd::new(&fd, PollFlags::IN)],
        Some(&Timespec {
            tv_sec: 2,
            tv_nsec: 0,
        }),
    )
    .unwrap();
    if ended == 0 {
        pidfd_send_signal(&fd, Signal::KILL).unwrap();
    }
    assert_eq!(ended, 1, "child survived abrupt parent exit");
}
