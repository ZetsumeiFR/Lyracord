//! Runs one ignored test of this binary in a process of its own: because it is expected to die, or
//! because nothing else may run beside it.

use std::process::{Command, Output};

const CHILD: &str = "LYRACORD_HOOK_CHILD";

/// Runs the ignored test `name` alone in a child process and returns how it ended.
pub fn run(name: &str) -> Output {
    let exe = std::env::current_exe().expect("the test binary path");
    Command::new(exe)
        .args(["--exact", name, "--ignored", "--nocapture"])
        .arg("--test-threads=1")
        .env(CHILD, "1")
        .output()
        .expect("the child runs")
}

/// Set in a child process whose `main` must not run.
const ALONE: &str = "LYRACORD_HOOK_ALONE";

/// Runs `cycles::cycles` in a child process that has only the one thread: it starts before
/// `main`, because the test harness runs even a single test beside its own thread.
pub fn run_alone() -> Output {
    let exe = std::env::current_exe().expect("the test binary path");
    Command::new(exe)
        .env(ALONE, "1")
        .output()
        .expect("the child runs")
}

/// An initializer of the test binary. A panic in it aborts the process.
extern "C" fn before_main() {
    if std::env::var_os(ALONE).is_some() {
        crate::cycles::cycles();
        // SAFETY: ends the process without running anything else in it.
        unsafe { libc::_exit(0) }
    }
}

#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static BEFORE_MAIN: extern "C" fn() = before_main;

/// Whether this process was started by [`run`]; the child tests do nothing otherwise.
pub fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}
