//! What is in a bundle, and the order in which it is signed.

use std::ffi::OsStr;
use std::fs::{self, File, Permissions};
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use plist::Dictionary;

use crate::error::{CopyError, at};

const SIGNATURE: &str = "_CodeSignature";

/// A program and not a library: the folder of a bundle's program holds programs, and libraries by their name.
pub fn is_program(code: &Path) -> bool {
    let is_library = code.extension() == Some(OsStr::new("dylib"));
    !is_library && code.components().any(|part| part.as_os_str() == "MacOS")
}

/// One thing to sign.
pub struct Unit {
    /// A file, or the bundle whose program it is.
    pub path: PathBuf,
    pub code: PathBuf,
}

/// What is in a bundle.
#[derive(Default)]
pub struct Contents {
    /// Every file with machine code.
    pub code: Vec<PathBuf>,
    /// Applications and frameworks inside.
    bundles: Vec<PathBuf>,
    pub infos: Vec<PathBuf>,
    pub signatures: Vec<PathBuf>,
}

impl Contents {
    pub fn read(app: &Path) -> Result<Self, CopyError> {
        let mut contents = Self::default();
        contents.add(app)?;
        Ok(contents)
    }

    fn add(&mut self, folder: &Path) -> Result<(), CopyError> {
        for (path, is_folder) in entries(folder)? {
            if !is_folder {
                if path.file_name() == Some(OsStr::new("Info.plist")) {
                    self.infos.push(path);
                } else if is_code(&path)? {
                    self.code.push(path);
                }
            } else if path.file_name() == Some(OsStr::new(SIGNATURE)) {
                self.signatures.push(path);
            } else {
                self.add(&path)?;
                let kind = path.extension().and_then(OsStr::to_str);
                if matches!(kind, Some("app" | "framework")) {
                    self.bundles.push(path);
                }
            }
        }
        Ok(())
    }

    /// Everything to sign, from the inside out, because a signature covers what is inside. The whole bundle is last.
    pub fn units(&self, app: &Path) -> Result<Vec<Unit>, CopyError> {
        let mut bundles = Vec::new();
        for bundle in self.bundles.iter().map(PathBuf::as_path).chain([app]) {
            bundles.push(Unit {
                path: bundle.to_owned(),
                code: main_program(bundle)?,
            });
        }
        let is_alone = |code: &&PathBuf| !bundles.iter().any(|bundle| bundle.code == **code);
        let alone: Vec<_> = self.code.iter().filter(is_alone).collect();
        let alone = alone.into_iter().map(|code| Unit {
            path: code.clone(),
            code: code.clone(),
        });
        let mut units: Vec<_> = alone.chain(bundles).collect();
        // A bundle has fewer parts in its path than anything in it.
        units.sort_by_key(|unit| std::cmp::Reverse(unit.path.components().count()));
        Ok(units)
    }
}

/// The program of an application, or the library of a framework.
pub fn main_program(bundle: &Path) -> Result<PathBuf, CopyError> {
    let application = bundle.join("Contents/Info.plist");
    let (info, folder) = if application.is_file() {
        (application, bundle.join("Contents/MacOS"))
    } else {
        (bundle.join("Resources/Info.plist"), bundle.to_owned())
    };
    let found: Dictionary = plist::from_file(&info).map_err(|source| CopyError::Info {
        path: info.clone(),
        source,
    })?;
    let name = found
        .get("CFBundleExecutable")
        .and_then(|name| name.as_string());
    name.map(|name| folder.join(name))
        .ok_or(CopyError::Kind(info))
}

fn is_code(path: &Path) -> Result<bool, CopyError> {
    let mut head = Vec::new();
    File::open(path)
        .and_then(|file| file.take(4).read_to_end(&mut head))
        .map_err(at(path))?;
    Ok(head == 0xfeed_facf_u32.to_le_bytes())
}

/// The paths in a folder, and which are folders.
pub fn entries(folder: &Path) -> Result<Vec<(PathBuf, bool)>, CopyError> {
    let read = fs::read_dir(folder).map_err(at(folder))?;
    read.map(|entry| {
        let entry = entry.map_err(at(folder))?;
        let kind = entry.file_type().map_err(at(folder))?;
        if kind.is_file() || kind.is_dir() {
            Ok((entry.path(), kind.is_dir()))
        } else {
            Err(CopyError::Kind(entry.path()))
        }
    })
    .collect()
}

/// On macOS the files share their place on the disk until one of them changes.
pub fn copy_folder(from: &Path, to: &Path) -> Result<(), CopyError> {
    fs::create_dir(to).map_err(at(to))?;
    for (path, is_folder) in entries(from)? {
        let new = to.join(path.file_name().unwrap_or_default());
        if is_folder {
            copy_folder(&path, &new)?;
            continue;
        }
        fs::copy(&path, &new).map_err(at(&path))?;
        // Only for the user, and always writable: see `check`.
        let mode = fs::metadata(&new).map_err(at(&new))?.permissions().mode();
        let mode = if mode & 0o111 == 0 { 0o600 } else { 0o700 };
        fs::set_permissions(&new, Permissions::from_mode(mode)).map_err(at(&new))?;
    }
    Ok(())
}
