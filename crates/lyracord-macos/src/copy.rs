//! Makes the copy, and keeps it.
//!
//! A copy is made in a folder of its own and takes its place in one step. So whatever interrupts this, the old copy or
//! the new one is there, and complete; what is left behind is removed the next time. Nobody else may start or make a
//! copy meanwhile: the launcher holds its lock for that.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use lyracord_core::copy::{APP, CopyRecord, PROGRAM};
use lyracord_core::paths::Paths;
use lyracord_guard::PREFIX;
use rustix::fs::{Access, CWD, RenameFlags, access, renameat_with};

use crate::contents::copy_folder;
use crate::dress::dress;
use crate::error::{CopyError, at};
use crate::identity::Original;
use crate::tools::{ToolError, Tools};

/// The official build that a copy is made of.
#[derive(Clone, Debug)]
pub struct Source<'a> {
    pub app: &'a Path,
    pub version: String,
    /// The hash of its package.
    pub package: String,
    pub original: Original<'a>,
}

/// A copy that can be started.
#[derive(Debug)]
pub struct Copy {
    pub app: PathBuf,
    pub program: PathBuf,
    /// Set when it was made just now and did not get the sign-in of the one before it.
    pub lost_sign_in: Option<ToolError>,
}

/// The place of the copy.
pub struct Copies<'a, T> {
    pub paths: &'a Paths,
    /// The guard's library of this installation.
    pub guard: &'a Path,
    pub tools: T,
}

impl<T: Tools> Copies<'_, T> {
    /// The copy of this build, which is made if it is not there. An existing one is looked through for changes.
    ///
    /// # Errors
    /// When there is none that can be used. An older copy is still in its place then.
    pub fn ready(&self, source: &Source<'_>) -> Result<Copy, CopyError> {
        self.retire()?;
        let folder = self.paths.copy();
        let mark = mark(self.guard)?;
        let known = CopyRecord::read(&folder).filter(|known| {
            known.package == source.package && known.guard == mark && known.data == self.paths.data
        });
        let lost_sign_in = match known {
            Some(known) => {
                self.check(&folder, &known)?;
                self.try_out(&folder)?;
                None
            }
            None => self.make(source, mark)?,
        };
        let app = folder.join(APP);
        let program = app.join(PROGRAM);
        Ok(Copy {
            app,
            program,
            lost_sign_in,
        })
    }

    /// Whether the copy is as it was made.
    fn check(&self, folder: &Path, record: &CopyRecord) -> Result<(), CopyError> {
        let changed = |source| CopyError::Changed {
            folder: folder.to_owned(),
            source,
        };
        let app = folder.join(APP);
        let program = app.join(PROGRAM);
        let found = fs::symlink_metadata(&program).map_err(at(&program))?;
        // The client moves itself to the folder of all applications when it cannot write its own program.
        let is_own = found.is_file() && found.nlink() == 1;
        if !is_own || access(&program, Access::WRITE_OK).is_err() {
            return Err(CopyError::Replaced(folder.to_owned()));
        }
        self.tools.verify(&app, None).map_err(changed)?;
        let code = self.tools.code(&program).map_err(changed)?;
        if code == record.code {
            Ok(())
        } else {
            Err(CopyError::Replaced(folder.to_owned()))
        }
    }

    /// Started by macOS, the program could tell nobody why it refuses. So a new copy only takes the place of an old one
    /// when it starts.
    fn try_out(&self, folder: &Path) -> Result<(), CopyError> {
        let program = folder.join(APP).join(PROGRAM);
        self.tools.try_out(&program).map_err(CopyError::Refused)
    }

    fn unfinished(&self) -> PathBuf {
        self.paths.data.join("client.new")
    }

    /// A client needs its copy for as long as it runs: for its helpers, and for its sign-in, which goes by its code.
    fn is_replaceable(&self) -> Result<(), CopyError> {
        let program = self.paths.copy().join(APP).join(PROGRAM);
        if self.tools.is_running(&program) {
            return Err(CopyError::Running);
        }
        Ok(())
    }

    fn make(&self, source: &Source<'_>, guard: String) -> Result<Option<ToolError>, CopyError> {
        self.is_replaceable()?;
        self.tools
            .verify(source.app, source.original.signer)
            .map_err(CopyError::Source)?;
        let new = self.unfinished();
        private_folder(&new)?;
        let app = new.join(APP);
        copy_folder(source.app, &app)?;
        dress(self, source.original, &app, &new)?;
        let record = CopyRecord {
            schema_version: CopyRecord::SCHEMA,
            version: source.version.clone(),
            package: source.package.clone(),
            guard,
            data: self.paths.data.clone(),
            code: self
                .tools
                .code(&app.join(PROGRAM))
                .map_err(CopyError::Sign)?,
        };
        record.write(&new).map_err(at(&new))?;
        self.check(&new, &record)?;
        self.try_out(&new)?;
        private_folder(&self.paths.copy_home())?;

        let folder = self.paths.copy();
        if fs::symlink_metadata(&folder).is_err() {
            fs::rename(&new, &folder).map_err(at(&folder))?;
            return Ok(None);
        }
        // It can have been started from the Dock meanwhile.
        self.is_replaceable()?;
        let lost = self.hand_over(&folder, &new).err();
        self.is_replaceable()?;
        renameat_with(CWD, &new, CWD, &folder, RenameFlags::EXCHANGE)
            .map_err(|error| at(&folder)(error.into()))?;
        self.retire()?;
        Ok(lost)
    }

    /// Nothing of a copy that was changed is run.
    fn hand_over(&self, old: &Path, new: &Path) -> Result<(), ToolError> {
        let Some(record) = CopyRecord::read(old) else {
            return Ok(());
        };
        if CopyRecord::read(new).is_some_and(|new| new.code == record.code) {
            // They have the same records already.
            return Ok(());
        }
        match self.check(old, &record) {
            Ok(()) => {}
            Err(CopyError::Changed { source, .. }) => return Err(source),
            Err(error) => {
                return Err(ToolError::Failed {
                    tool: old.join(APP),
                    message: error.to_string(),
                });
            }
        }
        let program = |folder: &Path| folder.join(APP).join(PROGRAM);
        self.tools.hand_over(&program(old), &program(new))
    }

    /// Removes a copy that is not in its place, with its records. That is an old one, or a new one whose making was
    /// interrupted.
    fn retire(&self) -> Result<(), CopyError> {
        let folder = self.unfinished();
        match fs::symlink_metadata(&folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            found => {
                found.map_err(at(&folder))?;
            }
        }
        let current = CopyRecord::read(&self.paths.copy()).map(|current| current.code);
        if let Some(record) = CopyRecord::read(&folder)
            && current.as_ref() != Some(&record.code)
            && self.check(&folder, &record).is_ok()
        {
            let program = folder.join(APP).join(PROGRAM);
            if let Err(error) = self.tools.forget(&program) {
                // No other program can read them.
                eprintln!("note: the stored sign-in of an old copy was not deleted: {error}");
            }
            // From here on it is no copy any more, so this is not tried again.
            CopyRecord::remove(&folder).map_err(at(&folder))?;
        }
        fs::remove_dir_all(&folder).map_err(at(&folder))
    }
}

/// The mark in the guard's library, which changes with its sources.
fn mark(guard: &Path) -> Result<String, CopyError> {
    let bytes = fs::read(guard).map_err(at(guard))?;
    let prefix = PREFIX.as_bytes();
    let start = bytes
        .windows(prefix.len())
        .position(|part| part == prefix)
        .ok_or_else(|| CopyError::Guard(guard.to_owned()))?;
    let mark = bytes[start..]
        .iter()
        .take(64)
        .take_while(|byte| **byte != b';');
    String::from_utf8(mark.copied().collect()).map_err(|_| CopyError::Guard(guard.to_owned()))
}

fn private_folder(folder: &Path) -> Result<(), CopyError> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)
        .map_err(at(folder))
}

#[cfg(test)]
mod tests;
