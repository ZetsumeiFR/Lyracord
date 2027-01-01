//! Replacing small files that another process may read at any time.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

/// Puts a complete file in place that only the user can read. A reader finds the old content or the
/// new one, also when this process is killed on the way. It is not made to survive a power cut.
///
/// Only one process at a time may replace the same file.
///
/// # Errors
/// When the file cannot be written; the old content is still there then.
pub fn replace(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut unfinished = path.as_os_str().to_owned();
    unfinished.push(".tmp");
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&unfinished)?
        .write_all(content)?;
    fs::rename(&unfinished, path)
}

/// Reads a file of at most `limit` bytes. Anything else at the path is an error: reading a pipe would
/// wait for its other end.
///
/// # Errors
/// When there is no such file or it cannot be read.
pub fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a file of the expected size",
        ));
    }
    fs::read(path)
}
