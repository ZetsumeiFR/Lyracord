//! The copy of the client on macOS, as the launcher describes it for itself and for the library.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::files;

/// The name of the copy's bundle, which is what the user sees.
pub const APP: &str = "Lyracord Phoenix.app";
/// The client's program in its bundle. macOS files the crashes of a program under its file name, and those of a regular
/// Discord are filed under `Discord`.
pub const PROGRAM: &str = "Contents/MacOS/Lyracord Phoenix";
const RECORD: &str = "copy.json";
const LARGEST_RECORD: u64 = 64 * 1024;

/// What the copy in a folder is made of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyRecord {
    pub schema_version: u32,
    /// Of the client.
    pub version: String,
    /// The hash of the official package.
    pub package: String,
    /// Which guard is in it.
    pub guard: String,
    /// The data folder that is written into it.
    pub data: PathBuf,
    /// The hash by which macOS knows the code of the program.
    pub code: String,
}

impl CopyRecord {
    /// Goes up when copies are made in another way, so that they are made again.
    pub const SCHEMA: u32 = 1;

    /// `None` when there is no readable record of this version.
    pub fn read(folder: &Path) -> Option<Self> {
        let bytes = files::read(&folder.join(RECORD), LARGEST_RECORD).ok()?;
        let record: Self = serde_json::from_slice(&bytes).ok()?;
        (record.schema_version == Self::SCHEMA).then_some(record)
    }

    /// From then on the folder holds no copy.
    ///
    /// # Errors
    /// When there is none that can be removed.
    pub fn remove(folder: &Path) -> io::Result<()> {
        std::fs::remove_file(folder.join(RECORD))
    }

    /// # Errors
    /// When it cannot be written.
    pub fn write(&self, folder: &Path) -> io::Result<()> {
        files::replace(&folder.join(RECORD), &serde_json::to_vec_pretty(self)?)
    }
}
