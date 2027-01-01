//! Turns a copied bundle into Lyracord's own.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use lyracord_core::copy::PROGRAM;
use lyracord_core::paths::Paths;
use plist::Dictionary;

use crate::contents::{Contents, is_program, main_program};
use crate::copy::Copies;
use crate::error::{CopyError, at};
use crate::identity::{self, Guard, Original};
use crate::program::add_library;
use crate::tools::Tools;

pub const GUARD: &str = "Contents/Frameworks/liblyracordguard.dylib";
/// As the program names it, whose folder is `Contents/MacOS`.
pub const GUARD_NAME: &str = "@executable_path/../Frameworks/liblyracordguard.dylib";

/// What belongs to Discord's signature, and what would tell macOS about actions of the regular client.
pub const LEFT_OUT: [&str; 3] = [
    "Contents/embedded.provisionprofile",
    "Contents/CodeResources",
    "Contents/Resources/Metadata.appintents",
];

/// The client takes these for the place of a regular Discord, or lets them overrule its data folder.
const HIDDEN: [&str; 5] = [
    "DISCORD_LAUNCHER_PATH",
    "DISCORD_LAUNCHER_BUNDLE_PATH",
    "DISCORD_DESKTOP_LOG_DIR",
    "DISCORD_USER_DATA_DIR",
    "LIBDISCORD_ROAMING_DIR",
];

/// Gives the bundle its identity, its guard and its signature.
///
/// # Errors
/// When a part of it cannot be changed or signed. The bundle is of no use then.
pub fn dress<T: Tools>(
    copies: &Copies<'_, T>,
    original: Original<'_>,
    app: &Path,
    work: &Path,
) -> Result<(), CopyError> {
    let program = app.join(PROGRAM);
    // Its helpers keep their names: the client looks for them by names that are written into it. It knows its own
    // program only by its place.
    let former = main_program(app)?;
    fs::rename(&former, &program).map_err(at(&former))?;
    let contents = Contents::read(app)?;
    let mut entitlements = Vec::new();
    for code in contents.code.iter().filter(|code| is_program(code)) {
        let had = copies.tools.entitlements(code).map_err(CopyError::Source)?;
        entitlements.push((code, identity::entitlements(&had, *code == program)));
    }
    for name in LEFT_OUT {
        remove(&app.join(name))?;
    }
    for folder in &contents.signatures {
        remove(folder)?;
    }
    let settings = settings(copies.paths)?;
    for path in &contents.infos {
        let unusable = |source| CopyError::Info {
            path: path.clone(),
            source,
        };
        let mut info: Dictionary = plist::from_file(path).map_err(unusable)?;
        identity::rename(&mut info, original, &settings);
        if let Some(id) = identity::leftover(&info, original) {
            return Err(CopyError::Identifier(id.to_owned()));
        }
        plist::to_file_xml(path, &info).map_err(unusable)?;
    }
    let guard = app.join(GUARD);
    fs::copy(copies.guard, &guard).map_err(at(&guard))?;
    let mut bytes = fs::read(&program).map_err(at(&program))?;
    add_library(&mut bytes, GUARD_NAME)?;
    fs::write(&program, bytes).map_err(at(&program))?;

    copies.tools.sign(&guard, None).map_err(CopyError::Sign)?;
    for unit in contents.units(app)? {
        let own = entitlements.iter().find(|(code, _)| **code == unit.code);
        let file = match own {
            Some((_, entitlements)) => {
                let file = work.join("entitlements.plist");
                plist::to_file_xml(&file, entitlements).map_err(|source| CopyError::Info {
                    path: file.clone(),
                    source,
                })?;
                Some(file)
            }
            None => None,
        };
        copies
            .tools
            .sign(&unit.path, file.as_deref())
            .map_err(CopyError::Sign)?;
    }
    Ok(())
}

fn settings(paths: &Paths) -> Result<Guard, CopyError> {
    let text = |path: PathBuf| match path.to_str() {
        Some(text) => Ok(text.to_owned()),
        None => Err(CopyError::Path(path)),
    };
    Ok(Guard {
        variables: vec![
            ("HOME", text(paths.copy_home())?),
            ("LIBDISCORD_DATA_DIR", text(paths.client_data())?),
            // For Lyracord's library, which looks for its files like every program of Lyracord's.
            ("LYRACORD_HOME", text(paths.data.clone())?),
        ],
        hidden: &HIDDEN,
        library: text(paths.copy_library())?,
    })
}

fn remove(path: &Path) -> Result<(), CopyError> {
    let removed = match fs::symlink_metadata(path) {
        Ok(found) if found.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => Err(error),
    };
    removed.map_err(at(path))
}
