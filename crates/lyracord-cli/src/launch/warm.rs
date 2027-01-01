//! Finds the sites before the client starts.
//!
//! Inside the client only one thread exists when the hooks are installed, and there the search takes
//! about two seconds. Here it runs on several threads, once for each build of the client and of
//! Lyracord, and leaves its answers in the cache, which the library checks against the running client.

use std::fmt::Write;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use lyracord_core::files;
use lyracord_image::Image;
use lyracord_locate::{Cache, SITES, Search, resolve};
use lyracord_phoenix::Build;

/// Says for what the search was made. The cache's own files decide whether an answer is right.
const STAMP: &str = "searched";

pub fn fill_cache(build: &Build, folder: &Path) -> Result<(), Box<dyn std::error::Error>> {
    // The search changes with this program, whose version alone would not tell two builds apart.
    let program = fs::metadata(std::env::current_exe()?)?;
    let mut stamp = String::new();
    writeln!(stamp, "{}", build.package_sha256())?;
    writeln!(stamp, "{} {}", env!("CARGO_PKG_VERSION"), program.len())?;
    writeln!(stamp, "{} {}", program.mtime(), program.mtime_nsec())?;
    let path = folder.join(STAMP);
    if files::read(&path, 4096).is_ok_and(|known| known == stamp.as_bytes()) {
        return Ok(());
    }
    let image = Image::open(build.main_binary())?;
    let report = resolve(&Search::new(&image), &SITES, Some(&Cache::new(folder)));
    if let Some(error) = report.cache_error {
        return Err(error.into());
    }
    fs::create_dir_all(folder)?;
    files::replace(&path, stamp.as_bytes())?;
    Ok(())
}
