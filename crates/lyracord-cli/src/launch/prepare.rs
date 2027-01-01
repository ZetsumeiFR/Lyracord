//! Whether the client gets Lyracord this time, and what the user has to know before it starts.

use std::fs;
use std::io;
use std::path::PathBuf;

use lyracord_core::paths::Paths;
use lyracord_core::recovery::{ProcessLock, Reason, RecoveryFile, Versions, boot_id};
use lyracord_core::settings::SettingsStore;

use super::{Mode, library, notify};

const TITLE: &str = "Discord starts without Lyracord";
pub const CANNOT_USE: &str = "The library of Lyracord cannot be used";

/// `None` when the client has to start without it, which the user is told.
pub fn usable_library() -> Option<PathBuf> {
    match library::find() {
        Ok(library) => Some(library),
        Err(reason) => {
            notify::show(
                TITLE,
                &format!("{CANNOT_USE}: {reason}. Installing Lyracord again repairs that."),
            );
            None
        }
    }
}

/// Draws the conclusions from the last start, while no client runs. Whether the library is loaded this
/// time.
pub fn wants_library(paths: &Paths, versions: &Versions, mode: &Mode) -> bool {
    // Also finds a folder in which the library could not take its own lock.
    let recovery = ProcessLock::running(&paths.data).and_then(|_running| {
        let file = RecoveryFile::new(&paths.data);
        if mode.normal {
            file.set_aside_unreadable()?;
        }
        let recovery = file.change(|state| {
            let boot = boot_id();
            state.settle(versions, &boot);
            if mode.normal {
                state.reset();
            }
            if mode.recovery {
                state.ask_for_recovery();
            }
            state.launched();
            state.recovery()
        })?;
        // It is about the last client. Without a new one from the library, there is nothing to say.
        match fs::remove_file(paths.status()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            Ok(()) | Err(_) => Ok(recovery),
        }
    });
    let reason = match recovery {
        Ok(None) => return true,
        Ok(Some(Reason::Asked)) if mode.recovery => {
            eprintln!("note: Discord starts without Lyracord until `lyracord launch --normal`");
            return false;
        }
        Ok(Some(reason)) => reason.to_string(),
        Err(error) => format!(
            "Lyracord cannot use its marker in {} ({})",
            paths.data.display(),
            error.kind()
        ),
    };
    notify::show(
        TITLE,
        &format!(
            "Lyracord is off: {reason}. To turn it on again, quit Discord and run \
             `lyracord launch --normal`. Your settings are kept. `lyracord doctor` tells more."
        ),
    );
    false
}

/// The library cannot show anything yet when it finds the files damaged.
pub fn tell_about_settings(paths: &Paths) {
    let problem = match SettingsStore::new(&paths.config).load() {
        Ok(loaded) => loaded.recovery.as_ref().map(|recovery| recovery.summary()),
        Err(error) => Some(error.summary()),
    };
    if let Some(problem) = problem {
        notify::show(
            "Lyracord cannot read its settings",
            &format!("In {}: {problem}.", paths.config.display()),
        );
    }
}
