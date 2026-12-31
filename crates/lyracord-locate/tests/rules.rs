//! What the cache takes for the rules of the search has to change whenever they do.

use std::fs;
use std::path::Path;
use std::process::Command;

#[path = "../build.rs"]
#[allow(dead_code, reason = "its main function runs before the build")]
mod build;

const CRATE: &str = env!("CARGO_MANIFEST_DIR");

fn copy(from: &Path, to: &Path) {
    if from.is_dir() {
        for entry in fs::read_dir(from).unwrap() {
            let name = entry.unwrap().file_name();
            copy(&from.join(&name), &to.join(&name));
        }
    } else {
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(from, to).unwrap();
    }
}

#[test]
fn every_file_that_decides_an_answer_is_part_of_the_rules() {
    assert_eq!(
        build::rules(Path::new(CRATE)),
        env!("LYRACORD_SEARCH_RULES")
    );
    let workspace = tempfile::tempdir().unwrap();
    let copied = workspace.path().join("crates/lyracord-locate");
    for source in build::SOURCES {
        copy(&Path::new(CRATE).join(source), &copied.join(source));
    }
    let before = build::rules(&copied);
    assert_eq!(
        before,
        env!("LYRACORD_SEARCH_RULES"),
        "depends on the folder"
    );
    for file in [
        "src/jumps.rs",
        "src/locator.rs",
        "src/resolve.rs",
        "src/search.rs",
        "src/cache.rs",
        "src/sites/typing.rs",
        "../lyracord-image/src/index.rs",
        "../lyracord-image/src/code/arm64.rs",
        "Cargo.toml",
        "../lyracord-image/Cargo.toml",
        "../../Cargo.toml",
        "../../Cargo.lock",
    ] {
        let path = copied.join(file);
        let text = fs::read(&path).unwrap();
        fs::write(&path, [&text[..], b"\n"].concat()).unwrap();
        assert_ne!(build::rules(&copied), before, "{file}");
        fs::write(&path, text).unwrap();
    }
    assert_eq!(build::rules(&copied), before);
    fs::rename(copied.join("src/jumps.rs"), copied.join("src/jumpt.rs")).unwrap();
    assert_ne!(
        build::rules(&copied),
        before,
        "another name in the same place"
    );
}

/// A small workspace with the real build script and a program that prints the value it was built with.
fn checkout(workspace: &Path, source: &str) {
    let locate = workspace.join("crates/lyracord-locate");
    let image = workspace.join("crates/lyracord-image");
    fs::create_dir_all(locate.join("src")).unwrap();
    fs::create_dir_all(image.join("src")).unwrap();
    let write = |path: &Path, text: &str| fs::write(path, text).unwrap();
    write(
        &workspace.join("Cargo.toml"),
        "[workspace]\nresolver = \"3\"\nmembers = [\"crates/*\"]\n",
    );
    copy(
        &Path::new(CRATE).join("../../Cargo.lock"),
        &workspace.join("Cargo.lock"),
    );
    let package = |name: &str| {
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n")
    };
    write(&image.join("Cargo.toml"), &package("lyracord-image"));
    write(&image.join("src/lib.rs"), "");
    write(
        &locate.join("Cargo.toml"),
        &(package("lyracord-locate") + "[build-dependencies]\nsha2 = \"0.11\"\n"),
    );
    copy(&Path::new(CRATE).join("build.rs"), &locate.join("build.rs"));
    write(
        &locate.join("src/main.rs"),
        &format!("fn main() {{ print!(\"{{}} {source}\", env!(\"LYRACORD_SEARCH_RULES\")); }}"),
    );
}

/// Builds and runs the program of a checkout, and compares what it prints with its own files.
fn assert_built_from(workspace: &Path, target: &Path, source: &str) {
    let output = Command::new(env!("CARGO"))
        .args(["run", "--quiet", "--offline", "-p", "lyracord-locate"])
        .arg("--target-dir")
        .arg(target)
        .current_dir(workspace)
        .output()
        .expect("cargo runs");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{error}");
    let rules = build::rules(&workspace.join("crates/lyracord-locate"));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{rules} {source}")
    );
}

#[test]
fn checkouts_that_share_a_target_folder_have_their_own_rules() {
    let folder = tempfile::tempdir().unwrap();
    let path = |name: &str| folder.path().join(name);
    let target = path("target");
    checkout(&path("first"), "one");
    checkout(&path("second"), "two");
    assert_built_from(&path("first"), &target, "one");
    assert_built_from(&path("second"), &target, "two");
    // Unchanged files would make cargo run the program of the other checkout, key and all.
    checkout(&path("first"), "one again");
    assert_built_from(&path("first"), &target, "one again");

    fs::rename(path("first"), path("moved")).unwrap();
    checkout(&path("moved"), "three");
    assert_built_from(&path("moved"), &target, "three");
}
