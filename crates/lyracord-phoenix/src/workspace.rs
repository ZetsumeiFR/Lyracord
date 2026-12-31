//! Creates the contents of a new build folder, with a journal entry for every step.

use std::collections::BTreeSet;
use std::fs::{self, File, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use crate::journal::{Chunk, FileStamp, FolderStamp, Journal, Line};
use crate::{Error, checkpoint, ownership};

/// The most that is written to a file in one step.
pub(crate) const CHUNK_SIZE: usize = 1024 * 1024;

/// A folder that this process fills. It creates new files only and never replaces anything.
#[derive(Debug)]
pub(crate) struct Workspace {
    root: PathBuf,
    journal: Journal,
    folders: BTreeSet<PathBuf>,
}

impl Workspace {
    /// Takes over the empty folder `root`.
    pub fn new(root: &Path) -> Result<Self, Error> {
        Ok(Self {
            root: root.to_owned(),
            journal: Journal::create(root)?,
            folders: BTreeSet::new(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Creates `path` and the folders above it, unless this workspace already did.
    pub fn folder(&mut self, path: &Path) -> Result<(), Error> {
        let mut missing: Vec<_> = path
            .ancestors()
            .filter(|path| !path.as_os_str().is_empty() && !self.folders.contains(*path))
            .collect();
        missing.reverse();
        for path in missing {
            let full = self.free(path)?;
            let path = path.to_owned();
            let line = Line::Folder {
                path: path.clone(),
                stamp: None,
            };
            self.journal.write(&line)?;
            fs::create_dir(&full).map_err(Error::at(&full))?;
            checkpoint::reached();
            let metadata = fs::symlink_metadata(&full).map_err(Error::at(&full))?;
            let stamp = Some(FolderStamp::of(&metadata));
            self.folders.insert(path.clone());
            self.journal.write(&Line::Folder { path, stamp })?;
        }
        Ok(())
    }

    /// Starts a new file, which `NewFile::finish` has to complete.
    pub fn file(&mut self, path: &Path) -> Result<NewFile<'_>, Error> {
        self.parent_of(path)?;
        let full = self.free(path)?;
        let path = path.to_owned();
        self.journal.write(&Line::File { path: path.clone() })?;
        let file = File::options()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&full)
            .map_err(Error::at(&full))?;
        checkpoint::reached();
        Ok(NewFile {
            workspace: self,
            path,
            full,
            file,
            size: 0,
        })
    }

    pub fn symbolic_link(&mut self, path: &Path, target: &Path) -> Result<(), Error> {
        let full = self.free(path)?;
        self.journal.write(&Line::Link {
            path: path.to_owned(),
            target: target.to_owned(),
        })?;
        symlink(target, &full).map_err(Error::at(&full))?;
        checkpoint::reached();
        self.finished(path)
    }

    /// The full path for something new. Checked before the journal announces it, because a second
    /// entry for the same path would replace what the journal knows about the first.
    fn free(&self, path: &Path) -> Result<PathBuf, Error> {
        let full = self.root.join(path);
        if ownership::exists(&full) {
            return Err(Error::at(&full)(io::ErrorKind::AlreadyExists.into()));
        }
        Ok(full)
    }

    /// Creates the folders that `path` needs.
    pub fn parent_of(&mut self, path: &Path) -> Result<(), Error> {
        path.parent().map_or(Ok(()), |parent| self.folder(parent))
    }

    /// Records that nothing is missing any more.
    pub fn complete(mut self) -> Result<(), Error> {
        self.journal.write(&Line::Complete)?;
        self.journal.sync()
    }

    fn finished(&mut self, path: &Path) -> Result<(), Error> {
        let full = self.root.join(path);
        let metadata = fs::symlink_metadata(&full).map_err(Error::at(&full))?;
        self.journal.write(&Line::Finished {
            path: path.to_owned(),
            stamp: FileStamp::of(&metadata),
        })
    }
}

#[derive(Debug)]
pub(crate) struct NewFile<'workspace> {
    workspace: &'workspace mut Workspace,
    path: PathBuf,
    full: PathBuf,
    file: File,
    size: u64,
}

impl NewFile<'_> {
    pub fn append(&mut self, bytes: &[u8]) -> Result<(), Error> {
        for bytes in bytes.chunks(CHUNK_SIZE) {
            let chunk = Line::Chunk(Chunk::of(bytes));
            self.workspace.journal.write(&chunk)?;
            if let Err(error) = self.file.write_all(bytes) {
                ownership::cut_back(&self.file, self.size);
                return Err(Error::at(&self.full)(error));
            }
            self.size += bytes.len() as u64;
            checkpoint::reached();
        }
        Ok(())
    }

    /// Returns the open file, positioned at its end.
    pub fn finish(self, executable: bool) -> Result<File, Error> {
        let mode = if executable { 0o755 } else { 0o644 };
        self.file
            .set_permissions(Permissions::from_mode(mode))
            .and_then(|()| checkpoint::sync(&self.file))
            .map_err(Error::at(&self.full))?;
        self.workspace.finished(&self.path)?;
        Ok(self.file)
    }
}
