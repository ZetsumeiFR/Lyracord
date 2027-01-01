use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use lyracord_api::SettingError;
use thiserror::Error;

/// Why a settings file could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileProblem {
    Missing,
    Damaged { reason: String },
}

impl fmt::Display for FileProblem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => formatter.write_str("missing"),
            Self::Damaged { reason } => write!(formatter, "damaged ({reason})"),
        }
    }
}

/// The settings came from the backup, which lacks the last saved change. The user must be told.
///
/// That change may have taken a permission back, so no permission in the backup counts: every
/// plugin's were withdrawn before anyone saw the settings, and the next save writes them so.
/// Which plugins are wanted, their settings and the theme are kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovery {
    /// What was wrong with the main file.
    pub problem: FileProblem,
    /// Where a save put the damaged file before writing a new one.
    pub kept_as: Option<PathBuf>,
    /// The plugins whose permissions were withdrawn, by their names in the file. Third-party
    /// ones stay off until the user agrees again. After the next save this list is gone; what
    /// remains is a wanted plugin whose manifest asks for more than is granted.
    pub withdrawn: BTreeSet<String>,
}

impl Recovery {
    /// Without paths and without anything from the files, for places that must not hold private data.
    pub fn summary(&self) -> &'static str {
        "the settings file is missing or damaged; its backup is used, without the last change and \
         without the permissions of third-party plugins"
    }
}

impl SettingsError {
    /// As [`Recovery::summary`].
    pub fn summary(&self) -> &'static str {
        match self {
            Self::Damaged { .. } => {
                "both settings files are damaged and not used; at a start every plugin is off then"
            }
            Self::NewerSchema { .. } => {
                "the settings were written by a newer Lyracord and are not used"
            }
            Self::Busy { .. } => "another Lyracord process is saving settings",
            Self::WriteProtected { .. } => "the settings file is write-protected",
            Self::Setting(_) => "a setting does not have a valid value",
            Self::Io { .. } => "the settings file cannot be read or written",
            Self::NotDurable { .. } => "the settings were saved, but a power cut could undo it",
        }
    }
}

impl fmt::Display for Recovery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            problem,
            kept_as,
            withdrawn,
        } = self;
        write!(
            formatter,
            "the settings file was {problem}; the backup was loaded, without the last change"
        )?;
        if let Some(path) = kept_as {
            write!(
                formatter,
                "; the damaged file is kept as {}",
                path.display()
            )?;
        }
        if !withdrawn.is_empty() {
            let names: Vec<&str> = withdrawn.iter().map(String::as_str).collect();
            write!(
                formatter,
                "; permissions were withdrawn and must be granted again for: {}",
                names.join(", ")
            )?;
        }
        Ok(())
    }
}

/// Unless a variant says otherwise, the settings on disk are as they were.
#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("another Lyracord process is saving settings (waited {} ms)", waited.as_millis())]
    Busy { waited: Duration },
    /// Nothing usable is left. Defaults are not put in place; the user must repair or remove
    /// the files.
    #[error("the settings file is {main} and its backup is {backup}")]
    Damaged {
        main: FileProblem,
        backup: FileProblem,
    },
    #[error("the settings use schema {found}, which needs a newer Lyracord")]
    NewerSchema { found: u64 },
    #[error("{} is write-protected", path.display())]
    WriteProtected { path: PathBuf },
    #[error(transparent)]
    Setting(#[from] SettingError),
    #[error("cannot {action} {}: {source}", path.display())]
    Io {
        action: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    /// The new settings are in place, but a power cut could still undo the save.
    #[error("settings saved, but {} could not be flushed to disk: {source}", path.display())]
    NotDurable { path: PathBuf, source: io::Error },
}
