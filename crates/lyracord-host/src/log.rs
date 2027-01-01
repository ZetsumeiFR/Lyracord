//! Lyracord's own log: a few lines for each start and what the plugins say. It holds no private data,
//! because everything that is given to it was written for it.

use std::fmt::Display;
use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;

use lyracord_plugins::jiff;

/// Then the file becomes the old one, and the old one before is gone.
const LARGEST_FILE: u64 = 1 << 20;

#[derive(Debug)]
pub(crate) struct Log {
    path: PathBuf,
    lines: String,
}

impl Log {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lines: String::new(),
        }
    }

    pub fn add(&mut self, source: impl Display, text: impl Display) {
        let time = jiff::Timestamp::now();
        self.lines += &format!("{time:.0} {source}: {text}\n");
    }

    /// Writes what was added since the last time. What cannot be written is given up.
    pub fn save(&mut self) -> io::Result<()> {
        let lines = std::mem::take(&mut self.lines);
        if lines.is_empty() {
            return Ok(());
        }
        if let Some(folder) = self.path.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(folder)?;
        }
        if fs::metadata(&self.path).is_ok_and(|file| file.len() > LARGEST_FILE) {
            fs::rename(&self.path, self.path.with_extension("old.log"))?;
        }
        OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&self.path)?
            .write_all(lines.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_log_makes_room_once() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("logs/lyracord.log");
        let mut log = Log::new(path.clone());
        log.add("test", "first");
        log.save().unwrap();
        fs::write(&path, vec![b'x'; 1 + (1 << 20)]).unwrap();
        log.add("test", "second");
        log.save().unwrap();
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.ends_with(" test: second\n"), "{text}");
        assert_eq!(fs::read_dir(folder.path().join("logs")).unwrap().count(), 2);
    }
}
