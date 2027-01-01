use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::program::ProgramError;
use crate::tools::ToolError;

/// Why there is no copy that can be started.
#[derive(Debug, Error)]
pub enum CopyError {
    #[error("{} cannot be used", .path.display())]
    Io { path: PathBuf, source: io::Error },
    #[error("the stored Discord build is not as Discord signed it")]
    Source(#[source] ToolError),
    #[error("{} holds something other than files and folders", .0.display())]
    Kind(PathBuf),
    #[error("{} cannot be read", .path.display())]
    Info { path: PathBuf, source: plist::Error },
    #[error("the guard cannot be put into Discord's program")]
    Program(#[from] ProgramError),
    #[error("{} is no guard of Lyracord", .0.display())]
    Guard(PathBuf),
    #[error("the path {} cannot be written into the copy", .0.display())]
    Path(PathBuf),
    #[error("the copy cannot be signed")]
    Sign(#[source] ToolError),
    #[error(
        "the copy of Discord in {} was changed. Quit Discord first, then delete that folder, and the next start makes a new one",
        .folder.display()
    )]
    Changed { folder: PathBuf, source: ToolError },
    #[error(
        "the program of the copy in {} was replaced, linked or made read-only. Quit Discord first, then \
         delete that folder, and the next start makes a new one",
        .0.display()
    )]
    Replaced(PathBuf),
    #[error("the copy of Discord is running. Quit it and try again")]
    Running,
    /// The guard says why, in the words that follow.
    #[error("the copy of Discord refuses to start. A newer Lyracord may help")]
    Refused(#[source] ToolError),
    #[error("a part of the copy would keep the identifier {0} of the regular Discord")]
    Identifier(String),
}

pub fn at(path: &Path) -> impl FnOnce(io::Error) -> CopyError {
    |source| CopyError::Io {
        path: path.to_owned(),
        source,
    }
}
