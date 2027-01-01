//! A client that does not get going.
//!
//! When a start hangs, the client does not end, and nobody draws a conclusion. Only the user can tell whether
//! it is really stuck, so the launcher says what it sees and what helps, and leaves the client alone.

use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use lyracord_core::recovery::{RecoveryFile, Stage};

use super::notify;

/// A client counts as healthy after 30 seconds. This leaves room for a slow computer.
const GENEROUS: Duration = Duration::from_secs(120);

/// Tells the user when the client is not healthy after a generous time. Ends when the result is dropped.
pub fn watch(data: &Path, pid: u32) -> Sender<()> {
    let (end, ended) = channel();
    let file = RecoveryFile::new(data);
    thread::spawn(move || {
        if is_stuck(&file, pid, GENEROUS, &ended) {
            notify::show(
                "Discord has not finished starting",
                "If it works, ignore this. If no window appears or it does not react, end Discord, for \
                 example in the system monitor, and start it again. After two such starts it starts \
                 without Lyracord; `lyracord launch --recovery` does that at once.",
            );
        }
    });
    end
}

/// Waits, and says whether the client still runs then without having been healthy.
pub(super) fn is_stuck(
    file: &RecoveryFile,
    pid: u32,
    after: Duration,
    ended: &Receiver<()>,
) -> bool {
    if ended.recv_timeout(after) != Err(RecvTimeoutError::Timeout) {
        return false;
    }
    // Without a marker of this client, the library did not even get that far.
    let is_healthy = file.load().is_ok_and(|state| {
        let run = state.run().filter(|run| run.pid() == pid);
        run.is_some_and(|run| run.stage() == Stage::Healthy)
    });
    !is_healthy
}
