use std::io;
use std::path::{Path, PathBuf};

use url::Url;

use crate::Sha256;

/// Why a build could not be fetched or read.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    #[error("refused to contact {0}: only HTTPS on discord.com and discordapp.net is allowed")]
    AddressNotAllowed(Url),
    #[error("{url} redirects to an address that cannot be read")]
    BadRedirect { url: Url },
    #[error("too many redirects, the last one to {0}")]
    TooManyRedirects(Url),
    #[error("{url} answered with HTTP status {status}")]
    Status { url: Url, status: u16 },
    #[error("the request to {url} failed")]
    Request {
        url: Url,
        #[source]
        source: Box<ureq::Error>,
    },
    #[error("the download from {url} was interrupted")]
    Interrupted {
        url: Url,
        #[source]
        source: io::Error,
    },
    #[error("the manifest is not usable")]
    Manifest(#[source] serde_json::Error),
    #[error("the package has more than the {expected} bytes the manifest announces")]
    PackageTooLarge { expected: u64 },
    #[error("the package has {actual} bytes, the manifest announces {expected}")]
    PackageTooShort { expected: u64, actual: u64 },
    #[error("the package has SHA-256 {actual}, the manifest announces {expected}")]
    WrongHash { expected: Sha256, actual: Sha256 },
    #[error("the package is not a readable archive")]
    Archive(#[source] io::Error),
    #[error("the package unpacks to more than {limit} bytes")]
    UnpackedTooLarge { limit: u64 },
    #[error("the package has more than {limit} entries")]
    TooManyEntries { limit: usize },
    #[error("the package entry {0:?} has a path outside the package")]
    UnsafePath(PathBuf),
    #[error("the package entry {0:?} has a name with control characters")]
    UnprintableName(PathBuf),
    #[error("the package entry {path:?} has more than {limit} levels")]
    TooManyLevels { path: PathBuf, limit: usize },
    #[error("the names in the package have more than {limit} bytes together")]
    NamesTooLong { limit: usize },
    #[error("the package link {link:?} points to {target:?}, which is not a file in the package")]
    UnsafeLink { link: PathBuf, target: PathBuf },
    #[error("the package entry {path:?} is neither a file, a folder nor a link")]
    UnsupportedEntry { path: PathBuf },
    #[error("the package has no main binary at {0:?}")]
    NoMainBinary(PathBuf),
    #[error("another process is fetching a build into {0:?}")]
    Busy(PathBuf),
    #[error("{0:?} is in the way: the store did not create it and needs this name; move it away")]
    Occupied(PathBuf),
    #[error("cannot access {path:?}")]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

impl Error {
    /// Every error of the `tar` library goes through here: it quotes names and numbers of the
    /// package as they are, and escape codes among them would reach the terminal.
    pub(crate) fn archive(source: io::Error) -> Self {
        let text = source.to_string().escape_debug().to_string();
        Self::Archive(io::Error::new(source.kind(), text))
    }

    /// Names the path in an I/O error, for `map_err`.
    pub(crate) fn at(path: &Path) -> impl FnOnce(io::Error) -> Self + '_ {
        |source| Self::Io {
            path: path.to_owned(),
            source,
        }
    }
}
