//! The marker of this process; what it means is in [`lyracord_core::recovery`].

use std::io;
use std::sync::OnceLock;

use lyracord_api::SiteId;
use lyracord_core::recovery::{End, ProcessLock, Reason, RecoveryFile, Stage, Versions, boot_id};

static MARKER: OnceLock<Marker> = OnceLock::new();

struct Marker {
    file: RecoveryFile,
    boot: String,
    /// Held until the process ends.
    _running: ProcessLock,
}

/// What the last starts mean for this one.
pub(crate) struct Verdict {
    pub recovery: Option<Reason>,
    pub off: Vec<SiteId>,
}

/// Settles the last run and writes the marker of this one.
///
/// # Errors
/// When the marker cannot be written. Nothing may be hooked then.
pub(crate) fn begin(
    file: RecoveryFile,
    running: ProcessLock,
    versions: &Versions,
) -> io::Result<Verdict> {
    let boot = boot_id();
    let pid = std::process::id();
    let settled = file.wait_for_end(pid, &boot);
    let verdict = settled.and_then(|()| {
        file.change(|state| {
            state.continue_as(pid, &boot);
            state.settle(versions, &boot);
            state.begin(pid, &boot);
            Verdict {
                recovery: state.recovery(),
                off: SiteId::ALL
                    .into_iter()
                    .filter(|site| state.is_off(*site))
                    .collect(),
            }
        })
    });
    // Kept in any case: another client must not take over while this one runs.
    drop(MARKER.set(Marker {
        file,
        boot,
        _running: running,
    }));
    verdict
}

fn marker() -> io::Result<&'static Marker> {
    MARKER.get().ok_or_else(|| io::ErrorKind::NotFound.into())
}

pub(crate) fn name(site: SiteId) -> io::Result<()> {
    marker()?.file.change(|state| state.name(site))
}

pub(crate) fn unname(site: SiteId) -> io::Result<()> {
    marker()?.file.change(|state| state.unname(site))
}

pub(crate) fn stage(stage: Stage) -> io::Result<()> {
    marker()?.file.change(|state| state.set_stage(stage))
}

/// The process ends with this code.
pub(crate) fn ended(code: i32) -> io::Result<()> {
    let marker = marker()?;
    let pid = std::process::id();
    marker
        .file
        .change(|state| state.end(pid, End::Exit(code), &marker.boot))
}
