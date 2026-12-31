use std::fmt;
use std::str::FromStr;

use thiserror::Error;

/// Something a plugin may do beyond reading its own settings and writing to the log.
///
/// Every manifest names what the plugin uses, and the host delivers and allows nothing else.
/// Who has to agree differs:
///
/// - A third-party plugin needs the user's consent, which the settings store keeps. While one
///   permission of its manifest is not granted, the host does not start it: it stays wanted, is
///   shown as unavailable, and the user is asked. That is also its state after the settings were
///   recovered from a backup, because a recovery withdraws every grant.
/// - A built-in plugin is part of Lyracord. Turning it on is the consent, so the host gives it
///   what its manifest names and never looks for a stored grant. A recovery does not stop it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Permission {
    /// Read, change or stop messages the user sends.
    MessageSend,
    /// Read, change or stop edits of the user's messages.
    MessageEdit,
    /// Read and change the names of uploaded files, or stop the upload.
    UploadName,
    /// See and stop typing notices.
    Typing,
    /// Stop usage and crash reports.
    Telemetry,
    /// Keep data of its own between sessions.
    Storage,
}

impl Permission {
    pub const ALL: [Self; 6] = [
        Self::MessageSend,
        Self::MessageEdit,
        Self::UploadName,
        Self::Typing,
        Self::Telemetry,
        Self::Storage,
    ];

    /// The stable name used in files and on the command line.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MessageSend => "message-send",
            Self::MessageEdit => "message-edit",
            Self::UploadName => "upload-name",
            Self::Typing => "typing",
            Self::Telemetry => "telemetry",
            Self::Storage => "storage",
        }
    }
}

impl fmt::Display for Permission {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A name that is not one of [`Permission::ALL`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown permission {0:?}")]
pub struct UnknownPermission(String);

impl FromStr for Permission {
    type Err = UnknownPermission;

    fn from_str(text: &str) -> Result<Self, UnknownPermission> {
        Self::ALL
            .into_iter()
            .find(|known| known.as_str() == text)
            .ok_or_else(|| UnknownPermission(text.to_owned()))
    }
}
