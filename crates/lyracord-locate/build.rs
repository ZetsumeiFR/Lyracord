//! Gives the cache a value that changes with the rules of the search.

use std::fs;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// Everything that decides an answer: the framework with its locators, the reader, and the versions
/// and features of the libraries they use.
pub const SOURCES: [&str; 6] = [
    "src",
    "Cargo.toml",
    "../lyracord-image/src",
    "../lyracord-image/Cargo.toml",
    "../../Cargo.toml",
    "../../Cargo.lock",
];

/// Read while the script runs: cargo uses one compiled script for all checkouts that share a target
/// folder, so the folder it was compiled in can be another one, or gone.
const FOLDER: &str = "CARGO_MANIFEST_DIR";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    for source in SOURCES {
        println!("cargo::rerun-if-changed={source}");
    }
    println!("cargo::rerun-if-env-changed={FOLDER}");
    let folder = std::env::var_os(FOLDER).expect("cargo names the folder");
    let rules = rules(Path::new(&folder));
    println!("cargo::rustc-env=LYRACORD_SEARCH_RULES={rules}");
}

/// A digest over the names and contents of all sources, seen from the folder of this crate.
pub fn rules(root: &Path) -> String {
    let mut files = Vec::new();
    for source in SOURCES {
        collect(root, Path::new(source), &mut files);
    }
    files.sort();
    let mut digest = Sha256::new();
    for file in files {
        let content = fs::read(root.join(&file)).expect("a source file");
        for part in [file.to_str().expect("UTF-8").as_bytes(), &content] {
            digest.update((part.len() as u64).to_le_bytes());
            digest.update(part);
        }
    }
    let digest = digest.finalize();
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn collect(root: &Path, path: &Path, files: &mut Vec<PathBuf>) {
    if root.join(path).is_dir() {
        for entry in fs::read_dir(root.join(path)).expect("a source folder") {
            let name = entry.expect("a source file").file_name();
            collect(root, &path.join(name), files);
        }
    } else {
        files.push(path.to_owned());
    }
}
