//! Fetches official Phoenix builds for tests and prints where they are.
//!
//! ```text
//! cargo run --release -p lyracord-phoenix --example phoenix-store -- fetch linux-x64
//! cargo run --release -p lyracord-phoenix --example phoenix-store -- fetch osx-arm64
//! export $(cargo run --release -p lyracord-phoenix --example phoenix-store -- paths)
//! ```
//!
//! The store is `~/.cache/lyracord/phoenix`, or the folder given after the other arguments.

use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use lyracord_phoenix::{OldBuilds, Platform, Store};

/// Phoenix expires 14 days after it was built, which is before it was published.
const MARGIN: &str = "expires less than 14 days after publication; keep a margin of a day";

const USAGE: &str = "usage: phoenix-store fetch <linux-x64|osx-arm64> [store] | paths [store]";

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args().skip(1).collect();
    let arguments: Vec<_> = arguments.iter().map(String::as_str).collect();
    let result = match arguments[..] {
        ["fetch", "linux-x64", ref store @ ..] => fetch(Platform::LinuxX64, store),
        ["fetch", "osx-arm64", ref store @ ..] => fetch(Platform::MacosArm64, store),
        ["paths", ref store @ ..] => paths(store),
        _ => Err(USAGE.into()),
    };
    let Err(error) = result else {
        return ExitCode::SUCCESS;
    };
    eprintln!("error: {error}");
    let mut cause = error.source();
    while let Some(error) = cause {
        eprintln!("  because: {error}");
        cause = error.source();
    }
    ExitCode::FAILURE
}

fn open(arguments: &[&str]) -> Result<Store, Box<dyn Error>> {
    let root = match arguments {
        [] => std::env::home_dir()
            .ok_or("the home folder is not known")?
            .join(".cache/lyracord/phoenix"),
        [root] => PathBuf::from(root),
        _ => return Err(USAGE.into()),
    };
    Ok(Store::new(root))
}

fn variable(platform: Platform) -> &'static str {
    match platform {
        Platform::LinuxX64 => "LYRACORD_TEST_ELF",
        Platform::MacosArm64 => "LYRACORD_TEST_MACHO",
    }
}

fn fetch(platform: Platform, store: &[&str]) -> Result<(), Box<dyn Error>> {
    let store = open(store)?;
    let fetched = store.fetch(platform, OldBuilds::KeepMainBinary)?;
    let build = fetched.build;
    println!("version={}", build.version());
    println!("downloaded={}", fetched.downloaded);
    println!("package_sha256={}", build.package_sha256());
    match build.time_since_publication(SystemTime::now()) {
        Some(time) => println!("hours_since_publication={}", time.as_secs() / 3600),
        None => println!("hours_since_publication=unknown"),
    }
    eprintln!("note: this build {MARGIN}");
    for notice in &fetched.notices {
        eprintln!("note: {notice}");
    }
    println!("folder={}", build.folder().display());
    println!("{}={}", variable(platform), build.main_binary().display());
    Ok(())
}

fn paths(store: &[&str]) -> Result<(), Box<dyn Error>> {
    let store = open(store)?;
    for platform in [Platform::LinuxX64, Platform::MacosArm64] {
        let selection = store.selection(platform)?;
        if let Some(notice) = selection.notice {
            eprintln!("note: {notice}");
        }
        let build = selection
            .current
            .ok_or_else(|| format!("no usable build for {}, fetch it", variable(platform)))?;
        println!("{}={}", variable(platform), build.main_binary().display());
    }
    Ok(())
}
