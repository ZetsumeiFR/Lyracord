use std::path::PathBuf;

/// Why an image could not be read. A damaged file gives one of these, never a panic.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("cannot read {path}")]
    Open {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{path} is not a regular file")]
    NotAFile { path: PathBuf },
    #[error("neither an ELF nor a Mach-O file")]
    UnknownFormat,
    #[error("not supported: {0}")]
    Unsupported(&'static str),
    #[error("the file ends inside {0}")]
    Truncated(&'static str),
    #[error("invalid {0}")]
    Malformed(&'static str),
    #[error("cannot read the running program: {0}")]
    Process(&'static str),
    #[error("cannot read the memory of the running program")]
    Memory(#[source] std::io::Error),
}

pub(crate) type Result<T> = std::result::Result<T, Error>;
