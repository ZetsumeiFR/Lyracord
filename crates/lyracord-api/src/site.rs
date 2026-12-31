use std::fmt;
use std::str::FromStr;

use thiserror::Error;

/// A place in Phoenix where Lyracord can step in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SiteId {
    /// The text of a message that is sent or edited.
    MessageSend,
    /// The name of a file that is uploaded.
    UploadName,
    /// The typing notice.
    Typing,
    /// Usage and crash reports.
    Telemetry,
    /// Lyracord's own pages in Discord's settings.
    Ui,
    /// The colors of the interface.
    Palette,
    /// The full-size image view.
    ImageViewer,
    /// The text of a code block.
    CodeBlock,
}

impl SiteId {
    pub const ALL: [Self; 8] = [
        Self::MessageSend,
        Self::UploadName,
        Self::Typing,
        Self::Telemetry,
        Self::Ui,
        Self::Palette,
        Self::ImageViewer,
        Self::CodeBlock,
    ];

    /// The stable name used in files and on the command line.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MessageSend => "message-send",
            Self::UploadName => "upload-name",
            Self::Typing => "typing",
            Self::Telemetry => "telemetry",
            Self::Ui => "ui",
            Self::Palette => "palette",
            Self::ImageViewer => "image-viewer",
            Self::CodeBlock => "code-block",
        }
    }
}

impl fmt::Display for SiteId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// A name that is not one of [`SiteId::ALL`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("unknown site {0:?}")]
pub struct UnknownSite(String);

impl FromStr for SiteId {
    type Err = UnknownSite;

    fn from_str(text: &str) -> Result<Self, UnknownSite> {
        Self::ALL
            .into_iter()
            .find(|known| known.as_str() == text)
            .ok_or_else(|| UnknownSite(text.to_owned()))
    }
}
