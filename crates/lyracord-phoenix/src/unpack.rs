//! Unpacks a package, a brotli-compressed tar archive, without trusting its contents.

use std::fs::File;
use std::io::{self, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

use tar::{Entry, EntryType};

use crate::Error;
use crate::archive::{Limits, for_each_entry, link_target, path_in_tree};
use crate::build::{PACKAGE, RECORD};
use crate::journal::JOURNAL;
use crate::workspace::{CHUNK_SIZE, Workspace};

/// Unpacks `package` into `tree`, and never replaces a file there.
///
/// After an error `tree` holds an unusable part of the package.
pub(crate) fn unpack(
    package: impl Read,
    tree: &mut Workspace,
    limits: Limits,
) -> Result<(), Error> {
    let mut links = Vec::new();
    for_each_entry(package, limits, |entry, contents| {
        unpack_entry(entry, contents, tree, &mut links)
    })?;
    create_links(tree, &links)
}

struct Link {
    /// Below the tree.
    path: PathBuf,
    target: PathBuf,
}

fn unpack_entry<R: Read>(
    entry: &mut Entry<'_, R>,
    contents: Option<&Path>,
    tree: &mut Workspace,
    links: &mut Vec<Link>,
) -> Result<(), Error> {
    let name = entry.path().map_err(Error::archive)?.into_owned();
    let kind = entry.header().entry_type();
    let path = path_in_tree(&name)?;
    if kind == EntryType::Directory {
        return tree.folder(&path);
    }
    if path.as_os_str().is_empty() {
        return Err(Error::UnsafePath(name));
    }
    match (kind, contents) {
        (EntryType::Regular, _) => write_file(entry, tree, &path),
        (EntryType::Link, Some(origin)) => copy_file(tree, origin, &path),
        (EntryType::Symlink, _) => {
            // Now, so that no link is ever created through another one.
            tree.parent_of(&path)?;
            let target = link_target(entry)?;
            links.push(Link { path, target });
            Ok(())
        }
        _ => Err(Error::UnsupportedEntry { path }),
    }
}

/// Creates an independent copy for a hard link to `origin`. Two names for one file could not be told
/// apart from an edit later: removing one changes the other's change time.
fn copy_file(tree: &mut Workspace, origin: &Path, path: &Path) -> Result<(), Error> {
    let source = tree.root().join(origin);
    let file = File::open(&source).map_err(Error::at(&source))?;
    let metadata = file.metadata().map_err(Error::at(&source))?;
    // Never more than the size that was counted, whatever happens to the file meanwhile.
    let mut file = file.take(metadata.len());
    let mut copy = tree.file(path)?;
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let chunk = file.by_ref().take(CHUNK_SIZE as u64);
        let count = { chunk }.read_to_end(&mut buffer);
        if count.map_err(Error::at(&source))? == 0 {
            break;
        }
        copy.append(&buffer)?;
    }
    let executable = metadata.permissions().mode() & 0o111 != 0;
    copy.finish(executable).map(drop)
}

fn write_file<R: Read>(
    entry: &mut Entry<'_, R>,
    tree: &mut Workspace,
    path: &Path,
) -> Result<(), Error> {
    let executable = entry.header().mode().map_err(Error::archive)? & 0o111 != 0;
    let mut left = entry.size();
    let mut file = tree.file(path)?;
    let mut buffer = Vec::new();
    while left > 0 {
        buffer.clear();
        let count = entry.take(CHUNK_SIZE as u64).read_to_end(&mut buffer);
        let count = count.map_err(Error::archive)?;
        if count == 0 {
            return Err(Error::archive(io::ErrorKind::UnexpectedEof.into()));
        }
        file.append(&buffer)?;
        left -= count as u64;
    }
    file.finish(executable).map(drop)
}

/// Creates the symbolic links once all files are in place, so that no file is written through one.
fn create_links(tree: &mut Workspace, links: &[Link]) -> Result<(), Error> {
    let refuse = |link: &Link| Error::UnsafeLink {
        link: link.path.clone(),
        target: link.target.clone(),
    };
    for link in links {
        if !stays_inside(link) {
            return Err(refuse(link));
        }
        tree.symbolic_link(&link.path, &link.target)?;
    }
    // Links can combine to leave the tree although each one looks harmless.
    let tree = tree.root();
    let tree = tree.canonicalize().map_err(Error::at(tree))?;
    for link in links {
        match tree.join(&link.path).canonicalize() {
            Ok(target) if target.starts_with(&tree) && !is_file_of_store(&tree, &target) => {}
            Ok(_) | Err(_) => return Err(refuse(link)),
        }
    }
    Ok(())
}

/// These files change or disappear, and are not part of the package.
fn is_file_of_store(tree: &Path, path: &Path) -> bool {
    [JOURNAL, PACKAGE, RECORD]
        .iter()
        .any(|name| tree.join(name) == path)
}

/// Whether the target, read as text, never climbs above the tree.
fn stays_inside(link: &Link) -> bool {
    let mut depth = link.path.components().count() - 1;
    for component in link.target.components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return false,
        }
    }
    !link.target.as_os_str().is_empty()
}

#[cfg(test)]
mod tests;
