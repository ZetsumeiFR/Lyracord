//! The folder that holds verified builds.
//!
//! ```text
//! <store>/<platform>/state.json                   which build is current, and what is the store's
//! <store>/<platform>/<version>-<package hash>/    a build: build.json, created.jsonl and the package
//! <store>/<platform>/lock                         held during a fetch
//! ```
//!
//! A build is unpacked in a new folder of its own and is never moved or replaced. Replacing
//! `state.json` is the one step that makes it current, so whatever interrupts a fetch, either the
//! old or the new build is current, and complete.
//!
//! The store deletes only what it can prove to be its own unchanged files. The rule for that is in
//! `ownership`; everything else is left alone and reported.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use sha2::Digest;
use ureq::http::header::LAST_MODIFIED;

use crate::archive::{LIMITS, list};
use crate::build::{Build, PACKAGE, Record};
use crate::ledger::Ledger;
use crate::manifest::{Manifest, Package};
use crate::notice::Notice;
use crate::ownership;
use crate::source::Source;
use crate::state::{Shelf, Status};
use crate::unpack::unpack;
use crate::workspace::{CHUNK_SIZE, Workspace};
use crate::{Error, Platform, Sha256};

const MAX_MANIFEST_SIZE: u64 = 1024 * 1024;

/// A folder of verified Phoenix builds.
#[derive(Debug)]
pub struct Store {
    root: PathBuf,
    source: Source,
}

/// What to do with builds that are neither current nor previous.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OldBuilds {
    Remove,
    /// Keep the main binary only, for tests that compare builds.
    KeepMainBinary,
}

/// The newest official build, as left in the store by [`Store::fetch`].
#[derive(Debug)]
pub struct Fetched {
    pub build: Build,
    /// False when the store already had this build.
    pub downloaded: bool,
    pub notices: Vec<Notice>,
}

/// The builds in use.
#[derive(Debug)]
pub struct Selection {
    /// The build of the last successful fetch, which is not the highest version after Discord went
    /// back to an older one. Nothing if there is none or if it is damaged.
    pub current: Option<Build>,
    /// The build that was current before, of another version.
    pub previous: Option<Build>,
    /// Set when the store's state was missing or damaged and had to be worked out, until a fetch
    /// has reported it.
    pub notice: Option<Notice>,
}

fn shelf(root: &Path, platform: Platform) -> Shelf {
    Shelf {
        platform,
        folder: root.join(platform.folder()),
    }
}

impl Selection {
    /// [`Store::selection`] for a program that must not contain anything that uses the network.
    ///
    /// # Errors
    /// As there.
    pub fn read(root: &Path, platform: Platform) -> Result<Self, Error> {
        let shelf = shelf(root, platform);
        let state = shelf.load()?;
        let read = |name: Option<String>| Build::read(platform, shelf.folder.join(name?));
        Ok(Self {
            current: read(state.current),
            previous: read(state.previous),
            notice: state.recovery.map(|recovery| recovery.notice()),
        })
    }
}

impl Store {
    /// A store in `root`, which is created by the first fetch.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            source: Source::official(),
        }
    }

    fn shelf(&self, platform: Platform) -> Shelf {
        shelf(&self.root, platform)
    }

    /// The current and the previous build. Changes nothing on disk.
    ///
    /// # Errors
    /// Fails when the store cannot be read. A store that does not exist yet is empty.
    pub fn selection(&self, platform: Platform) -> Result<Selection, Error> {
        Selection::read(&self.root, platform)
    }

    /// The complete builds for `platform`, highest version first. A damaged one is left out, and
    /// replaced when it is fetched again.
    ///
    /// # Errors
    /// Fails when the store cannot be read. A store that does not exist yet is empty.
    pub fn builds(&self, platform: Platform) -> Result<Vec<Build>, Error> {
        let shelf = self.shelf(platform);
        let state = shelf.load()?;
        let complete = state.folders.iter();
        let complete = complete.filter(|folder| folder.status == Status::Complete);
        let mut builds: Vec<_> = complete
            .filter_map(|folder| Build::read(platform, shelf.folder.join(&folder.name)))
            .collect();
        builds.sort_by_key(|build| std::cmp::Reverse(build.version()));
        Ok(builds)
    }

    /// Makes the newest stable build the current one, downloading it if needed, then retires builds
    /// that are neither current nor previous.
    ///
    /// # Errors
    /// After any error the build that was current still is. [`Error::Busy`] means that another
    /// process is fetching for the same platform.
    pub fn fetch(&self, platform: Platform, old_builds: OldBuilds) -> Result<Fetched, Error> {
        let mut ledger = Ledger::open(self.shelf(platform))?;
        // Left behind when an earlier fetch was killed. Before the download, because it needs room.
        ledger.finish_leftovers()?;

        let url = self.source.manifest_url(platform);
        let body = self.source.get(&url)?.into_body().into_reader();
        let mut manifest = Vec::new();
        // Read first: `serde_json` would read on after an error, and wait for one more timeout each time.
        body.take(MAX_MANIFEST_SIZE)
            .read_to_end(&mut manifest)
            .map_err(|source| Error::Interrupted { url, source })?;
        let Manifest { full: package } =
            serde_json::from_slice(&manifest).map_err(Error::Manifest)?;

        let (downloaded, (name, build)) = match ledger.find(package.sha256) {
            Some(stored) => (false, stored),
            None => (true, self.install(&package, platform, &mut ledger)?),
        };
        ledger.select(&name)?;
        ledger.retire(old_builds)?;
        Ok(Fetched {
            build,
            downloaded,
            notices: ledger.close()?,
        })
    }

    fn install(
        &self,
        package: &Package,
        platform: Platform,
        ledger: &mut Ledger,
    ) -> Result<(String, Build), Error> {
        let sequence = ledger.next_sequence();
        let name = ledger.create_folder(package.version, package.sha256)?;
        let folder = ledger.path(&name);
        match self.fill(package, platform, sequence, &folder) {
            Ok(build) => Ok((name, build)),
            Err(error) => {
                // If this fails as well, the folder stays entered as incomplete and the next fetch
                // tries again. The first error is the one that explains what went wrong.
                drop(ledger.remove(&name));
                Err(error)
            }
        }
    }

    /// Downloads, verifies and unpacks `package` into the empty `folder`.
    fn fill(
        &self,
        package: &Package,
        platform: Platform,
        sequence: u64,
        folder: &Path,
    ) -> Result<Build, Error> {
        let mut workspace = Workspace::new(folder)?;
        let (mut file, published_at) = self.download(package, &mut workspace)?;
        let record = Record {
            schema_version: Record::SCHEMA,
            version: package.version,
            package_sha256: package.sha256,
            published_at,
            sequence,
            contents: list(&file, LIMITS)?,
        };
        record.write(&mut workspace)?;
        file.rewind().map_err(Error::at(&folder.join(PACKAGE)))?;
        unpack(file, &mut workspace, LIMITS)?;
        ownership::remove_file(folder, Path::new(PACKAGE))?;
        workspace.complete()?;
        Build::read(platform, folder.to_owned())
            .ok_or_else(|| Error::NoMainBinary(platform.main_binary().into()))
    }

    /// Returns the verified file, ready to be read, and its upload time.
    fn download(
        &self,
        package: &Package,
        workspace: &mut Workspace,
    ) -> Result<(File, Option<u64>), Error> {
        let response = self.source.get(&package.url)?;
        let published_at = response
            .headers()
            .get(LAST_MODIFIED)
            .and_then(|date| httpdate::parse_http_date(date.to_str().ok()?).ok())
            .and_then(|date| Some(date.duration_since(UNIX_EPOCH).ok()?.as_secs()));

        let mut file = workspace.file(Path::new(PACKAGE))?;
        // One byte more than announced is enough to know that the package is too large.
        let mut body = response.into_body().into_reader().take(package.size + 1);
        let mut hash = sha2::Sha256::new();
        let mut buffer = vec![0; CHUNK_SIZE];
        let mut filled = 0;
        let mut received = 0;
        loop {
            let count = body
                .read(&mut buffer[filled..])
                .map_err(|source| Error::Interrupted {
                    url: package.url.clone(),
                    source,
                })?;
            if count == 0 {
                break;
            }
            received += count as u64;
            if received > package.size {
                return Err(Error::PackageTooLarge {
                    expected: package.size,
                });
            }
            hash.update(&buffer[filled..filled + count]);
            filled += count;
            if filled == buffer.len() {
                file.append(&buffer)?;
                filled = 0;
            }
        }
        file.append(&buffer[..filled])?;
        if received < package.size {
            return Err(Error::PackageTooShort {
                expected: package.size,
                actual: received,
            });
        }
        let actual = Sha256::from(<[u8; 32]>::from(hash.finalize()));
        if actual != package.sha256 {
            return Err(Error::WrongHash {
                expected: package.sha256,
                actual,
            });
        }
        let mut file = file.finish(false)?;
        let path = Path::new(PACKAGE);
        file.rewind().map_err(Error::at(path))?;
        Ok((file, published_at))
    }
}

#[cfg(test)]
mod tests;
