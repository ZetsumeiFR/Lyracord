//! What only macOS can do for the copy.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use lyracord_guard::TASK;
use lyracord_guard::records::Task;
use plist::Dictionary;
use thiserror::Error;

const CODESIGN: &str = "/usr/bin/codesign";

/// How long the program of a copy may take to pass its records on. macOS looks through a program of this size at its
/// first start, which takes seconds.
const PATIENCE: Duration = Duration::from_secs(60);
const LOOK_AGAIN: Duration = Duration::from_millis(5);

#[derive(Debug, Error)]
pub enum ToolError {
    #[error("{tool} does not start")]
    Start { tool: PathBuf, source: io::Error },
    #[error("{tool} says: {message}")]
    Failed { tool: PathBuf, message: String },
    #[error("{} gives an answer that is not understood", .0.display())]
    Answer(PathBuf),
    #[error("{} did not end in time", .0.display())]
    Endless(PathBuf),
}

/// [`Apple`], or what stands in for it in a test.
pub trait Tools {
    /// Whether everything in the bundle is as it was signed, and by whom if `signer` is a rule about that.
    ///
    /// # Errors
    /// When it is not.
    fn verify(&self, app: &Path, signer: Option<&str>) -> Result<(), ToolError>;
    /// # Errors
    /// When they cannot be read.
    fn entitlements(&self, program: &Path) -> Result<Dictionary, ToolError>;
    /// Signs one library or one bundle, whose contents are signed already. `entitlements` is for a program.
    ///
    /// # Errors
    /// When that fails.
    fn sign(&self, code: &Path, entitlements: Option<&Path>) -> Result<(), ToolError>;
    /// The hash by which macOS knows this code.
    ///
    /// # Errors
    /// When there is none.
    fn code(&self, program: &Path) -> Result<String, ToolError>;
    /// Whether a process runs this program.
    fn is_running(&self, program: &Path) -> bool;
    /// Runs the program up to the point where the client's own code would begin.
    ///
    /// # Errors
    /// When it does not get there, with what the guard in it says.
    fn try_out(&self, program: &Path) -> Result<(), ToolError>;
    /// Lets the program of the old copy give its records to that of the new one.
    ///
    /// # Errors
    /// When the new one may not have all of them.
    fn hand_over(&self, old: &Path, new: &Path) -> Result<(), ToolError>;
    /// Lets the program of a copy delete its records.
    ///
    /// # Errors
    /// When there may be some left.
    fn forget(&self, program: &Path) -> Result<(), ToolError>;
}

/// The signing tool that is a part of every macOS.
#[derive(Clone, Copy, Debug)]
pub struct Apple;

fn run(command: &mut Command) -> Result<(Vec<u8>, String), ToolError> {
    let tool = PathBuf::from(command.get_program());
    command.stdin(Stdio::null()).env("LC_ALL", "C");
    let output = match command.output() {
        Ok(output) => output,
        Err(source) => return Err(ToolError::Start { tool, source }),
    };
    let errors = String::from_utf8_lossy(&output.stderr).into_owned();
    if output.status.success() {
        Ok((output.stdout, errors))
    } else {
        Err(ToolError::Failed {
            tool,
            message: errors.trim().replace('\n', "; "),
        })
    }
}

fn task(program: &Path, task: Task) -> Command {
    let mut command = Command::new(program);
    command
        .env(TASK, task.as_str())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

fn start(command: &mut Command) -> Result<Child, ToolError> {
    command.spawn().map_err(|source| ToolError::Start {
        tool: command.get_program().into(),
        source,
    })
}

/// Waits for the end, for a limited time.
fn finish(mut child: Child, program: &Path) -> Result<(), ToolError> {
    let failed = |message: String| ToolError::Failed {
        tool: program.to_owned(),
        message,
    };
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < PATIENCE => thread::sleep(LOOK_AGAIN),
            Ok(None) => {
                // It may have ended just now.
                let _ = child.kill();
                let _ = child.wait();
                return Err(ToolError::Endless(program.to_owned()));
            }
            Err(error) => return Err(failed(error.to_string())),
        }
    };
    if status.success() {
        return Ok(());
    }
    // One short line; more than a pipe holds would have kept it from ending.
    let mut errors = String::new();
    let read = child
        .stderr
        .take()
        .map(|mut from| from.read_to_string(&mut errors));
    match read {
        Some(Ok(1..)) => Err(failed(errors.trim().to_owned())),
        _ => Err(failed(status.to_string())),
    }
}

impl Tools for Apple {
    fn verify(&self, app: &Path, signer: Option<&str>) -> Result<(), ToolError> {
        let mut command = Command::new(CODESIGN);
        command.args(["--verify", "--deep", "--strict"]);
        if let Some(signer) = signer {
            command.arg(format!("-R={signer}"));
        }
        run(command.arg(app)).map(drop)
    }

    fn entitlements(&self, program: &Path) -> Result<Dictionary, ToolError> {
        let mut command = Command::new(CODESIGN);
        command.args(["--display", "--entitlements", "-", "--xml"]);
        let (text, _) = run(command.arg(program))?;
        if text.is_empty() {
            return Ok(Dictionary::new());
        }
        plist::from_bytes(&text).map_err(|_| ToolError::Answer(CODESIGN.into()))
    }

    fn sign(&self, code: &Path, entitlements: Option<&Path>) -> Result<(), ToolError> {
        let mut command = Command::new(CODESIGN);
        command.args(["--force", "--sign", "-", "--options", "runtime"]);
        command.arg("--timestamp=none");
        if let Some(entitlements) = entitlements {
            command.arg("--entitlements").arg(entitlements);
        }
        run(command.arg(code)).map(drop)
    }

    fn code(&self, program: &Path) -> Result<String, ToolError> {
        let (_, text) = run(Command::new(CODESIGN)
            .args(["--display", "--verbose=4"])
            .arg(program))?;
        text.lines()
            .find_map(|line| line.strip_prefix("CDHash="))
            .map(str::to_owned)
            .ok_or_else(|| ToolError::Answer(CODESIGN.into()))
    }

    fn is_running(&self, program: &Path) -> bool {
        #[cfg(target_os = "macos")]
        return !crate::running::running(program).is_empty();
        #[cfg(not(target_os = "macos"))]
        {
            // There is no copy to run.
            let _ = program;
            false
        }
    }

    fn try_out(&self, program: &Path) -> Result<(), ToolError> {
        finish(start(&mut task(program, Task::Check))?, program)
    }

    fn hand_over(&self, old: &Path, new: &Path) -> Result<(), ToolError> {
        let mut giver = start(task(old, Task::Give).stdout(Stdio::piped()))?;
        let records = giver.stdout.take();
        let records = records.ok_or_else(|| ToolError::Answer(old.to_owned()))?;
        let taker = start(task(new, Task::Take).stdin(records));
        let given = finish(giver, old);
        finish(taker?, new)?;
        given
    }

    fn forget(&self, program: &Path) -> Result<(), ToolError> {
        finish(start(&mut task(program, Task::Forget))?, program)
    }
}
