//! Hashes everything in the workspace that ends up in the program or in the library.

use std::path::Path;
use std::{fs, io};

use sha2::{Digest, Sha256};

/// Folders of a crate that are no part of it.
const LEFT_OUT: [&str; 4] = ["benches", "examples", "target", "tests"];

fn add(path: &Path, hash: &mut Sha256) -> io::Result<()> {
    if path.is_dir() {
        let mut entries: Vec<_> = fs::read_dir(path)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(fs::DirEntry::file_name);
        for entry in entries {
            if !LEFT_OUT.iter().any(|name| entry.file_name() == *name) {
                add(&entry.path(), hash)?;
            }
        }
        return Ok(());
    }
    println!("cargo::rerun-if-changed={}", path.display());
    let content = fs::read(path)?;
    hash.update(path.as_os_str().as_encoded_bytes());
    hash.update(content.len().to_le_bytes());
    hash.update(content);
    Ok(())
}

fn main() -> io::Result<()> {
    let mut hash = Sha256::new();
    // Relative to this crate, so that the place of the workspace does not matter.
    for path in ["../../Cargo.lock", "../../Cargo.toml", "../../wit", ".."] {
        add(Path::new(path), &mut hash)?;
    }
    let short: String = hash
        .finalize()
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    println!("cargo::rustc-env=LYRACORD_SOURCES={short}");
    Ok(())
}
