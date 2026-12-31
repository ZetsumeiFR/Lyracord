//! What the store created in one build folder, and how to recognize each piece later.
//!
//! The journal is a file in the build folder. A line announces every step before it happens, and
//! another one describes the result, so that a killed process leaves a journal that covers
//! everything it did.

use std::collections::HashMap;
use std::fs::{self, File, Metadata};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use sha2::Digest;

use crate::archive::path_in_tree;
use crate::{Error, Sha256, checkpoint, ownership};

pub(crate) const JOURNAL: &str = "created.jsonl";
const FORMAT: &str = "lyracord-phoenix-created-1";

/// Tells a folder from its copies, and from a later folder with the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FolderStamp {
    inode: u64,
    /// Nanoseconds since 1970, where the file system knows.
    born: Option<u64>,
}

/// Tells a finished file from its copies, from a later file with the same name, and from itself
/// after an edit: every change to a file sets its change time, which no program can choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct FileStamp {
    inode: u64,
    size: u64,
    modified: [i64; 2],
    changed: [i64; 2],
}

impl FolderStamp {
    pub fn of(metadata: &Metadata) -> Self {
        let born = metadata.created().ok();
        let born = born.and_then(|born| born.duration_since(UNIX_EPOCH).ok());
        Self {
            inode: metadata.ino(),
            born: born.and_then(|born| u64::try_from(born.as_nanos()).ok()),
        }
    }
}

impl FileStamp {
    pub fn of(metadata: &Metadata) -> Self {
        Self {
            inode: metadata.ino(),
            size: metadata.size(),
            modified: [metadata.mtime(), metadata.mtime_nsec()],
            changed: [metadata.ctime(), metadata.ctime_nsec()],
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Line {
    /// The first line binds the journal to one folder under one name.
    Header {
        format: String,
        folder: String,
        stamp: FolderStamp,
    },
    /// Without a stamp the folder is only announced.
    Folder {
        path: PathBuf,
        stamp: Option<FolderStamp>,
    },
    File {
        path: PathBuf,
    },
    /// What is about to be appended to the last announced file.
    Chunk(Chunk),
    Link {
        path: PathBuf,
        target: PathBuf,
    },
    Finished {
        path: PathBuf,
        stamp: FileStamp,
    },
    /// The whole build is in place.
    Complete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Chunk {
    pub size: usize,
    pub sha256: Sha256,
}

impl Chunk {
    pub fn of(bytes: &[u8]) -> Self {
        Self {
            size: bytes.len(),
            sha256: Sha256::from(<[u8; 32]>::from(sha2::Sha256::digest(bytes))),
        }
    }
}

/// How to recognize something the store created.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Proof {
    Folder(Option<FolderStamp>),
    /// The process was killed while it wrote these chunks.
    Unfinished(Vec<Chunk>),
    UnfinishedLink(PathBuf),
    Finished(FileStamp),
}

/// The contents of a journal.
#[derive(Debug, Default)]
pub(crate) struct Created {
    /// In the order of creation, by the path below the build folder.
    pub items: Vec<(PathBuf, Proof)>,
    /// Where each path is in `items`.
    index: HashMap<PathBuf, usize>,
    pub complete: bool,
}

#[derive(Debug)]
pub(crate) struct Journal {
    file: File,
    size: u64,
}

impl Journal {
    /// Starts the journal of the new, empty `folder`.
    pub fn create(folder: &Path) -> Result<Self, Error> {
        let header = header(folder).ok_or_else(|| Error::Occupied(folder.to_owned()))?;
        let path = folder.join(JOURNAL);
        let mut file = File::create_new(&path).map_err(Error::at(&path))?;
        checkpoint::reached();
        file.write_all(&header).map_err(Error::at(&path))?;
        checkpoint::reached();
        let size = header.len() as u64;
        Ok(Self { file, size })
    }

    pub fn write(&mut self, line: &Line) -> Result<(), Error> {
        let error = Error::at(Path::new(JOURNAL));
        let line = match encode(line) {
            Ok(line) => line,
            Err(source) => return Err(error(source.into())),
        };
        // In one call, so that a kill leaves either nothing or the whole line.
        if let Err(source) = self.file.write_all(&line) {
            ownership::cut_back(&self.file, self.size);
            return Err(error(source));
        }
        self.size += line.len() as u64;
        checkpoint::reached();
        Ok(())
    }

    pub fn sync(&self) -> Result<(), Error> {
        checkpoint::sync(&self.file).map_err(Error::at(Path::new(JOURNAL)))
    }
}

impl Created {
    /// Nothing unless `folder` holds the journal that was written in this very folder, under its
    /// present name, and that nobody else has written in. An empty journal is one that a kill
    /// stopped before its first line.
    pub fn read(folder: &Path) -> Option<Self> {
        let header = header(folder)?;
        let path = folder.join(JOURNAL);
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        let bytes = fs::read(path).ok()?;
        if bytes.is_empty() {
            return Some(Self::default());
        }
        let lines = bytes.strip_prefix(&*header)?;
        if !lines.is_empty() && !lines.ends_with(b"\n") {
            return None;
        }
        let mut created = Self::default();
        for line in lines.split_inclusive(|byte| *byte == b'\n') {
            created.add(serde_json::from_slice(line).ok()?)?;
        }
        Some(created)
    }

    fn add(&mut self, line: Line) -> Option<()> {
        let (path, proof) = match line {
            Line::Header { .. } => return None,
            Line::Complete => {
                self.complete = true;
                return Some(());
            }
            Line::Chunk(chunk) => {
                let Some((_, Proof::Unfinished(chunks))) = self.items.last_mut() else {
                    return None;
                };
                chunks.push(chunk);
                return Some(());
            }
            Line::Folder { path, stamp } => (path, Proof::Folder(stamp)),
            Line::File { path } => (path, Proof::Unfinished(Vec::new())),
            Line::Link { path, target } => (path, Proof::UnfinishedLink(target)),
            Line::Finished { path, stamp } => (path, Proof::Finished(stamp)),
        };
        if path_in_tree(&path).ok()? != path || path.as_os_str().is_empty() {
            return None;
        }
        checkpoint::examined();
        if let Some(known) = self.index.get(&path) {
            self.items[*known].1 = proof;
        } else {
            self.index.insert(path.clone(), self.items.len());
            self.items.push((path, proof));
        }
        Some(())
    }

    pub fn proof(&self, path: &Path) -> Option<&Proof> {
        checkpoint::examined();
        self.index.get(path).map(|known| &self.items[*known].1)
    }
}

/// The first line for `folder`, if that is a real folder.
fn header(folder: &Path) -> Option<Vec<u8>> {
    let metadata = fs::symlink_metadata(folder).ok()?;
    let name = folder.file_name()?.to_str()?;
    let line = Line::Header {
        format: FORMAT.to_owned(),
        folder: name.to_owned(),
        stamp: FolderStamp::of(&metadata),
    };
    metadata.is_dir().then(|| encode(&line).ok())?
}

fn encode(line: &Line) -> serde_json::Result<Vec<u8>> {
    let mut text = serde_json::to_vec(line)?;
    text.push(b'\n');
    Ok(text)
}
