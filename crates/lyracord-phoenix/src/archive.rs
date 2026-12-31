//! Reads a package, a brotli-compressed tar archive, within limits.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use brotli_decompressor::Decompressor;
use serde::{Deserialize, Serialize};
use tar::{Archive, Entry, EntryType};

use crate::Error;

const BUFFER_SIZE: usize = 64 * 1024;
/// What one entry may use for its own description, long names included. `tar` loads it whole.
/// The longest name in the real packages has 122 bytes, and the tar format needs 512 bytes for it.
const MAX_HEADERS: u64 = 16 * 1024;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// Folders that only appear in the path of something else count as well.
    pub entries: usize,
    /// The sum of all file sizes, copies for hard links included.
    pub bytes: u64,
    /// The sum of all names, which stay in memory. Again with the folders.
    pub names: usize,
}

/// The deepest path in the real packages has 9 levels. Each level costs work when a build is removed.
const MAX_LEVELS: usize = 64;

/// Real packages had 307 files in 265 folders, and 1 GB, at the end of 2026.
pub(crate) const LIMITS: Limits = Limits {
    entries: 20_000,
    bytes: 4 << 30,
    names: 4 << 20,
};

/// Something an archive creates, by its path below the tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Item {
    pub path: PathBuf,
    /// Only for regular files.
    pub size: Option<u64>,
}

/// Lists what [`unpack`] would create, without creating anything.
pub(crate) fn list(package: impl Read, limits: Limits) -> Result<Vec<Item>, Error> {
    let mut items = Vec::new();
    for_each_entry(package, limits, |entry, _| {
        let regular = entry.header().entry_type() == EntryType::Regular;
        items.push(Item {
            path: path_in_tree(&entry.path().map_err(Error::archive)?)?,
            size: regular.then_some(entry.size()),
        });
        Ok(())
    })?;
    Ok(items)
}

/// Whether `file` holds the beginning of what `path` contains in the package, and nothing else.
pub(crate) fn is_beginning_of(
    package: &mut (impl Read + Seek),
    path: &Path,
    file: &File,
) -> Result<bool, Error> {
    // A hard link has the contents of an earlier entry.
    let mut origin = None;
    for_each_entry(&mut *package, LIMITS, |entry, contents| {
        if path_in_tree(&entry.path().map_err(Error::archive)?)? == path {
            origin = contents.map(Path::to_owned);
        }
        Ok(())
    })?;
    package.rewind().map_err(Error::archive)?;
    let mut found = false;
    for_each_entry(package, LIMITS, |entry, contents| {
        let is_regular = entry.header().entry_type() == EntryType::Regular;
        if is_regular && contents.is_some() && contents == origin.as_deref() {
            found = is_beginning(BufReader::new(file), entry).map_err(Error::archive)?;
        }
        Ok(())
    })?;
    Ok(found)
}

fn is_beginning(mut file: impl BufRead, whole: &mut impl Read) -> io::Result<bool> {
    let mut expected = Vec::new();
    loop {
        let bytes = file.fill_buf()?;
        let count = bytes.len();
        if count == 0 {
            return Ok(true);
        }
        expected.clear();
        whole.take(count as u64).read_to_end(&mut expected)?;
        if expected != bytes {
            return Ok(false);
        }
        file.consume(count);
    }
}

pub(crate) type PackageEntry<'a, R> = Entry<'a, Metered<Decompressor<R>>>;

/// What the package has described so far. The next entry is judged by it before anything is done.
struct Described {
    limits: Limits,
    bytes_left: u64,
    names_left: usize,
    paths: HashSet<PathBuf>,
    files: HashMap<PathBuf, Contents>,
}

#[derive(Clone)]
struct Contents {
    /// The regular file that the package stores them in.
    origin: PathBuf,
    size: u64,
}

impl Described {
    /// Returns where the contents are, for a regular file and for a hard link to one.
    fn add<R: Read>(&mut self, entry: &Entry<'_, R>) -> Result<Option<PathBuf>, Error> {
        let path = path_in_tree(&entry.path().map_err(Error::archive)?)?;
        let target = entry.link_name_bytes().map_or(0, |target| target.len());
        self.use_names(entry.path_bytes().len() + target)?;
        for above in path.ancestors() {
            if above.as_os_str().is_empty() || !self.paths.insert(above.to_owned()) {
                break;
            }
            if self.paths.len() > self.limits.entries {
                let limit = self.limits.entries;
                return Err(Error::TooManyEntries { limit });
            }
            if above != path {
                self.use_names(above.as_os_str().len())?;
            }
        }
        self.use_bytes(entry.size())?;
        let contents = match entry.header().entry_type() {
            EntryType::Regular => Contents {
                origin: path.clone(),
                size: entry.size(),
            },
            EntryType::Link => {
                let target = link_target(entry)?;
                let Some(contents) = self.files.get(&path_in_tree(&target)?).cloned() else {
                    return Err(Error::UnsafeLink { link: path, target });
                };
                self.use_bytes(contents.size)?;
                contents
            }
            _ => return Ok(None),
        };
        let origin = contents.origin.clone();
        self.files.insert(path, contents);
        Ok(Some(origin))
    }

    fn use_bytes(&mut self, count: u64) -> Result<(), Error> {
        let limit = self.limits.bytes;
        let left = self.bytes_left.checked_sub(count);
        self.bytes_left = left.ok_or(Error::UnpackedTooLarge { limit })?;
        Ok(())
    }

    fn use_names(&mut self, count: usize) -> Result<(), Error> {
        let limit = self.limits.names;
        let left = self.names_left.checked_sub(count);
        self.names_left = left.ok_or(Error::NamesTooLong { limit })?;
        Ok(())
    }
}

pub(crate) fn link_target<R: Read>(entry: &Entry<'_, R>) -> Result<PathBuf, Error> {
    let target = entry.link_name().map_err(Error::archive)?;
    Ok(target.unwrap_or_default().into_owned())
}

/// Calls `action` with every entry and, for a file or a hard link, the path of the regular file that
/// stores its contents.
pub(crate) fn for_each_entry<R: Read>(
    package: R,
    limits: Limits,
    mut action: impl FnMut(&mut PackageEntry<'_, R>, Option<&Path>) -> Result<(), Error>,
) -> Result<(), Error> {
    let allowance = Rc::new(Cell::new(MAX_HEADERS));
    let mut archive = Archive::new(Metered {
        inner: Decompressor::new(package, BUFFER_SIZE),
        allowance: Rc::clone(&allowance),
    });
    let unreadable = |source| match allowance.get() {
        0 => Error::UnpackedTooLarge {
            limit: limits.bytes,
        },
        _ => Error::archive(source),
    };
    let mut described = Described {
        limits,
        bytes_left: limits.bytes,
        names_left: limits.names,
        paths: HashSet::new(),
        files: HashMap::new(),
    };
    for (index, entry) in archive.entries().map_err(Error::archive)?.enumerate() {
        if index >= limits.entries {
            return Err(Error::TooManyEntries {
                limit: limits.entries,
            });
        }
        let mut entry = entry.map_err(unreadable)?;
        let contents = described.add(&entry)?;
        allowance.set(entry.size().saturating_add(MAX_HEADERS));
        action(&mut entry, contents.as_deref())?;
        // Whatever the action did not read is skipped here, before the allowance shrinks again.
        io::copy(&mut entry, &mut io::sink()).map_err(unreadable)?;
        allowance.set(MAX_HEADERS);
    }
    Ok(())
}

/// A reader that fails once its allowance is used up, whatever the archive claims.
pub(crate) struct Metered<R> {
    inner: R,
    allowance: Rc<Cell<u64>>,
}

impl<R: Read> Read for Metered<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let left = self.allowance.get();
        if left == 0 {
            return Err(io::Error::other("the archive is larger than allowed"));
        }
        let count = (&mut self.inner).take(left).read(buffer)?;
        self.allowance.set(left - count as u64);
        Ok(count)
    }
}

/// Drops `.` parts and refuses every path that is not strictly downwards, or that could disturb the
/// terminal in which an error shows it.
pub(crate) fn path_in_tree(name: &Path) -> Result<PathBuf, Error> {
    if name.to_string_lossy().contains(char::is_control) {
        return Err(Error::UnprintableName(name.to_owned()));
    }
    let mut path = PathBuf::new();
    for component in name.components() {
        match component {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(Error::UnsafePath(name.to_owned()));
            }
        }
    }
    if path.components().count() > MAX_LEVELS {
        return Err(Error::TooManyLevels {
            path,
            limit: MAX_LEVELS,
        });
    }
    Ok(path)
}
