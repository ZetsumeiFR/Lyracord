//! One build in the store, and the file that describes it.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::archive::Item;
use crate::ownership::exists;
use crate::workspace::Workspace;
use crate::{Error, Platform, Sha256, Version};

pub(crate) const RECORD: &str = "build.json";
/// The package while it is being downloaded and unpacked.
pub(crate) const PACKAGE: &str = "package";

/// A complete build in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    folder: PathBuf,
    platform: Platform,
    record: Record,
}

/// The contents of `build.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Record {
    pub schema_version: u32,
    pub version: Version,
    pub package_sha256: Sha256,
    /// Seconds since 1970, or nothing when the server did not say.
    pub published_at: Option<u64>,
    /// Counts the downloads for this platform, to tell their order without a clock.
    pub sequence: u64,
    /// Everything the package creates. It tells whether a build is complete, and gives no
    /// permission to delete: `ownership` explains what does.
    pub contents: Vec<Item>,
}

impl Record {
    pub const SCHEMA: u32 = 2;

    pub fn write(&self, workspace: &mut Workspace) -> Result<(), Error> {
        let path = Path::new(RECORD);
        let mut text = serde_json::to_vec(self)
            .map_err(|error| Error::at(&workspace.root().join(path))(error.into()))?;
        text.push(b'\n');
        let mut file = workspace.file(path)?;
        file.append(&text)?;
        file.finish(false).map(drop)
    }

    /// Nothing when there is no readable record.
    pub fn read(folder: &Path) -> Option<Self> {
        let record: Self = serde_json::from_slice(&fs::read(folder.join(RECORD)).ok()?).ok()?;
        (record.schema_version == Self::SCHEMA).then_some(record)
    }

    /// Whether everything is in `folder`, judged by names and sizes.
    pub fn is_complete(&self, folder: &Path) -> bool {
        self.contents.iter().all(|item| item.is_in(folder))
    }

    /// Whether nothing of the package but its main binary is left in `folder`.
    pub fn is_reduced(&self, folder: &Path, platform: Platform) -> bool {
        let main = Path::new(platform.main_binary());
        let is_as_expected = |item: &Item| item.is_in(folder) == (item.path == main);
        self.contents.iter().all(is_as_expected) && !self.has_more_than(folder, main)
    }

    /// Whether anything is at a path of the package other than `main`.
    pub fn has_more_than(&self, folder: &Path, main: &Path) -> bool {
        let mut others = self.contents.iter().filter(|item| {
            // The folders above the main binary have to stay with it.
            !main.starts_with(&item.path)
        });
        others.any(|item| exists(&folder.join(&item.path)))
    }
}

impl Item {
    fn is_in(&self, folder: &Path) -> bool {
        let metadata = fs::symlink_metadata(folder.join(&self.path));
        metadata.is_ok_and(|found| self.size.is_none_or(|size| found.len() == size))
    }
}

impl Build {
    pub fn version(&self) -> Version {
        self.record.version
    }

    pub fn package_sha256(&self) -> Sha256 {
        self.record.package_sha256
    }

    /// The build's own folder. The package's contents are below `files`.
    pub fn folder(&self) -> &Path {
        &self.folder
    }

    /// The client itself, an ELF or Mach-O file.
    pub fn main_binary(&self) -> PathBuf {
        self.folder.join(self.platform.main_binary())
    }

    /// When Discord published the package. This is not the build date, which is earlier: by seven
    /// minutes in the one case that could be compared. The package itself does not say when it was
    /// built, because all dates in it are the same constant.
    pub fn published_at(&self) -> Option<SystemTime> {
        UNIX_EPOCH.checked_add(Duration::from_secs(self.record.published_at?))
    }

    /// The time from the publication of the package to `now`, zero if the clock is behind.
    ///
    /// Phoenix stops working 14 days after it was *built*, so a build expires before this reaches
    /// 14 days. Leave a margin, such as one day, when deciding whether a build is still usable.
    pub fn time_since_publication(&self, now: SystemTime) -> Option<Duration> {
        let published_at = self.published_at()?;
        Some(now.duration_since(published_at).unwrap_or_default())
    }

    /// Nothing when the record or the main binary is missing.
    pub(crate) fn read(platform: Platform, folder: PathBuf) -> Option<Self> {
        let build = Self {
            record: Record::read(&folder)?,
            folder,
            platform,
        };
        build.main_binary().is_file().then_some(build)
    }
}
