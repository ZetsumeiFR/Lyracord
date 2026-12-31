use std::fmt;
use std::path::PathBuf;

/// Something a caller should tell the user.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Notice {
    /// The state file was missing or damaged. The builds were found again by their own records,
    /// the last downloaded one counts as current, and nothing was deleted.
    Recovered {
        found: usize,
        /// Where the damaged file is now, once a fetch has replaced it.
        set_aside: Option<PathBuf>,
    },
    /// A folder is not needed any more, but it holds files that the store did not write, or that
    /// were changed since. They were left alone, and the store will not touch the folder again.
    ForeignFiles(PathBuf),
    /// A folder looks like a build, but nothing proves that this store created it. It may be a
    /// copy. It may be used, but the store never deletes anything in it.
    Unproven(PathBuf),
    /// A folder is not needed any more and could not be removed. The next fetch tries again.
    NotRemoved { path: PathBuf, reason: String },
    /// Something else was at the place of the state file. It was renamed to this path.
    SetAside(PathBuf),
}

impl fmt::Display for Notice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Recovered { found, set_aside } => {
                write!(
                    formatter,
                    "the store's state file was missing or damaged; {found} builds were found again"
                )?;
                match set_aside {
                    Some(path) => write!(formatter, ", the damaged file is now {path:?}"),
                    None => Ok(()),
                }
            }
            Self::ForeignFiles(path) => write!(
                formatter,
                "{path:?} is not used any more and was not removed, \
                 because it holds files the store did not write or that were changed"
            ),
            Self::Unproven(path) => write!(
                formatter,
                "{path:?} looks like a build but may be a copy, so nothing in it will be deleted"
            ),
            Self::NotRemoved { path, reason } => {
                write!(formatter, "{path:?} could not be removed: {reason}")
            }
            Self::SetAside(path) => write!(
                formatter,
                "an unexpected file was in the place of the state file; it is now {path:?}"
            ),
        }
    }
}
