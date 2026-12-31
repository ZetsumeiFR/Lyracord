//! The rule for destroying anything on disk, and the only code that does.
//!
//! **The rule.** A path may be deleted only if a record of the store describes the very object that
//! is there now:
//!
//! 1. *Which record?* The journal in the build folder. It counts only in the folder it was written
//!    in, under the same name: its first line holds that folder's inode and birth time. A copied,
//!    restored or renamed folder therefore gives no permission, nor does a journal that someone
//!    else wrote in.
//! 2. *Is the permission current?* It ends when a build has been removed or reduced, because the
//!    journal is deleted then. `state.json` decides what is no longer needed, but never gives
//!    permission by itself, so an old or a rebuilt one cannot do harm.
//! 3. *Is it still what the store wrote?* A finished file or link must have the same inode, size,
//!    modification time and change time. A file that a killed process was writing must consist of
//!    exactly the chunks that were announced, or be the beginning of that file in the package. An
//!    unfinished link must have its target. Every folder above must be the one the store created,
//!    not a link or a replacement.
//!
//! Folders are only ever removed when they are empty. An empty folder or an empty file that the
//! store had announced needs no further proof, because nothing in it can be lost.
//!
//! Whatever fails a check stays, and the caller reports it: a leftover is better than a lost file.
//! The same holds for overwriting. The store creates new files and never replaces one, except for
//! `state.json`, and that only while it holds exactly what the store put there last.
//!
//! Contents are not hashed again for finished files. The change time already reveals every edit,
//! and unlike a hash it also tells a user's identical copy from the store's own file.
//!
//! What the rule cannot exclude is another program that replaces a file in the instant between the
//! check and the deletion or the rename.
#![expect(
    clippy::disallowed_methods,
    reason = "this module is where the rule is enforced"
)]

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use crate::archive::is_beginning_of;
use crate::build::PACKAGE;
use crate::journal::{Chunk, Created, FileStamp, FolderStamp, JOURNAL, Proof};
use crate::{Error, checkpoint};

/// Removes the build in `folder` as far as the rule allows. Returns whether the folder is gone.
/// After an error it can be repeated.
pub(crate) fn remove_build(folder: &Path) -> Result<bool, Error> {
    remove_items(folder, |_| true)?;
    if fs::symlink_metadata(folder).is_ok_and(|found| !found.is_dir()) {
        return Ok(false);
    }
    remove_empty_folder(folder)
}

/// Removes everything but `kept` from the build in `folder`, as far as the rule allows.
/// After an error it can be repeated.
pub(crate) fn reduce_build(folder: &Path, kept: &[&Path]) -> Result<(), Error> {
    remove_items(folder, |path| !kept.contains(&path))
}

/// Removes one file from a build that is still being created.
pub(crate) fn remove_file(folder: &Path, path: &Path) -> Result<(), Error> {
    let created = Created::read(folder).unwrap_or_default();
    created
        .proof(path)
        .map_or(Ok(()), |proof| remove_item(folder, &created, path, proof))
}

/// Afterwards the journal is gone, and with it every permission in this folder.
fn remove_items(folder: &Path, unwanted: impl Fn(&Path) -> bool) -> Result<(), Error> {
    let Some(created) = Created::read(folder) else {
        return Ok(());
    };
    for (path, proof) in created.items.iter().rev() {
        if unwanted(path) {
            remove_item(folder, &created, path, proof)?;
        }
    }
    // Read and recognized above as this folder's own journal, down to its last line.
    unlink(&folder.join(JOURNAL))
}

fn remove_item(folder: &Path, created: &Created, path: &Path, proof: &Proof) -> Result<(), Error> {
    let full = folder.join(path);
    match is_ours(folder, created, path, proof) {
        Ok(false) => Ok(()),
        Ok(true) if matches!(proof, Proof::Folder(_)) => remove_empty_folder(&full).map(drop),
        Ok(true) => unlink(&full),
        Err(error) if cannot_exist(&error) => Ok(()),
        Err(error) => Err(Error::at(&full)(error)),
    }
}

/// Whether nothing is at the path, or nothing can be: below a file, or with a name that the system
/// does not accept. A refused package may have announced such a path.
fn cannot_exist(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::NotADirectory
            | io::ErrorKind::InvalidFilename
            | io::ErrorKind::InvalidInput
    )
}

/// Part 3 of the rule.
fn is_ours(folder: &Path, created: &Created, path: &Path, proof: &Proof) -> io::Result<bool> {
    for parent in path.ancestors().skip(1) {
        if parent.as_os_str().is_empty() {
            continue;
        }
        let found = fs::symlink_metadata(folder.join(parent))?;
        let expected = Proof::Folder(Some(FolderStamp::of(&found)));
        if !found.is_dir() || created.proof(parent) != Some(&expected) {
            return Ok(false);
        }
    }
    let full = folder.join(path);
    let found = fs::symlink_metadata(&full)?;
    Ok(match proof {
        Proof::Folder(stamp) => {
            // An announced folder without a stamp is removed only if it is empty, like any other.
            found.is_dir() && stamp.is_none_or(|stamp| stamp == FolderStamp::of(&found))
        }
        Proof::Unfinished(chunks) => {
            found.is_file()
                && (consists_of(&full, chunks)? || is_half_written(folder, created, path)?)
        }
        Proof::UnfinishedLink(target) => found.is_symlink() && fs::read_link(&full)? == *target,
        Proof::Finished(stamp) => !found.is_dir() && *stamp == FileStamp::of(&found),
    })
}

/// Whether the file holds the first of `chunks`, each one whole, and nothing else.
fn consists_of(path: &Path, chunks: &[Chunk]) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut left = file.metadata()?.len();
    for chunk in chunks {
        if left == 0 {
            break;
        }
        let mut bytes = Vec::new();
        (&mut file)
            .take(chunk.size as u64)
            .read_to_end(&mut bytes)?;
        if Chunk::of(&bytes) != *chunk {
            return Ok(false);
        }
        left -= chunk.size as u64;
    }
    Ok(left == 0)
}

/// Whether the file is what a kill in the middle of a write leaves of a file in the package. Only
/// the package itself can tell, so it has to be there, and to be the store's own.
fn is_half_written(folder: &Path, created: &Created, path: &Path) -> io::Result<bool> {
    let name = Path::new(PACKAGE);
    let Some(proof @ Proof::Finished(_)) = created.proof(name) else {
        return Ok(false);
    };
    if path == name || !is_ours(folder, created, name, proof)? {
        return Ok(false);
    }
    let mut package = File::open(folder.join(name))?;
    let file = File::open(folder.join(path))?;
    // Not readable as a package means that it proves nothing.
    Ok(is_beginning_of(&mut package, path, &file).unwrap_or(false))
}

/// Cuts a file that this process is writing back to the part that was written completely. After a
/// failed write the rest could not be recognized any more.
pub(crate) fn cut_back(file: &File, size: u64) {
    // The failed write is the error worth reporting. Without the cut the file is merely left alone.
    drop(file.set_len(size));
}

/// Returns whether there is no such folder any more. A folder with anything in it stays.
fn remove_empty_folder(path: &Path) -> Result<bool, Error> {
    match fs::remove_dir(path) {
        Ok(()) => {
            checkpoint::reached();
            Ok(true)
        }
        Err(error) => match error.kind() {
            io::ErrorKind::NotFound => Ok(true),
            io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotADirectory => Ok(false),
            _ => Err(Error::at(path)(error)),
        },
    }
}

fn unlink(path: &Path) -> Result<(), Error> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => {
            result.map_err(Error::at(path))?;
            checkpoint::reached();
            Ok(())
        }
    }
}

/// Removes a state file that was never put in place. `is_own` judges its contents; an empty file
/// has nothing to lose.
pub(crate) fn remove_unfinished_state(
    path: &Path,
    is_own: impl Fn(&[u8]) -> bool,
) -> Result<(), Error> {
    if !fs::symlink_metadata(path).is_ok_and(|found| found.is_file()) {
        return Ok(());
    }
    let bytes = fs::read(path).map_err(Error::at(path))?;
    if bytes.is_empty() || is_own(&bytes) {
        unlink(path)?;
    }
    Ok(())
}

/// Puts the finished state file `new` in the place of `path`. What is there is overwritten only
/// if it is `known`, the state this process read or wrote last. Anything else is renamed first, and
/// its new path returned.
pub(crate) fn replace_state(
    new: &Path,
    path: &Path,
    known: Option<&[u8]>,
) -> Result<Option<PathBuf>, Error> {
    let regular = fs::symlink_metadata(path).is_ok_and(|found| found.is_file());
    let is_known = regular && known.is_some_and(|known| fs::read(path).is_ok_and(|it| it == known));
    let aside = if is_known { None } else { set_aside(path)? };
    fs::rename(new, path).map_err(Error::at(path))?;
    checkpoint::reached();
    Ok(aside)
}

/// Renames whatever is at `path` to a name that nothing has.
pub(crate) fn set_aside(path: &Path) -> Result<Option<PathBuf>, Error> {
    if !exists(path) {
        return Ok(None);
    }
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(".damaged");
    let aside = free_path(&path.with_file_name(name));
    fs::rename(path, &aside).map_err(Error::at(path))?;
    checkpoint::reached();
    Ok(Some(aside))
}

/// `path`, or the first of `path-2`, `path-3` and so on that does not exist.
pub(crate) fn free_path(path: &Path) -> PathBuf {
    let numbered = (2_u32..).map(|number| {
        let mut name = path.as_os_str().to_owned();
        name.push(format!("-{number}"));
        PathBuf::from(name)
    });
    std::iter::once(path.to_owned())
        .chain(numbered)
        .find(|path| !exists(path))
        .unwrap_or_else(|| path.to_owned())
}

pub(crate) fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// Opens the lock file without changing what is in it. It is never deleted.
pub(crate) fn open_lock(path: &Path) -> Result<File, Error> {
    // Opening a pipe, for example, would wait forever.
    if fs::symlink_metadata(path).is_ok_and(|found| !found.is_file()) {
        return Err(Error::Occupied(path.to_owned()));
    }
    File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(Error::at(path))
}
