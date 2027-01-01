//! Which plugin files could not be prepared, so that a start does not spend seconds on them again.
#[cfg(test)]
mod tests;
use crate::{SandboxError, wire};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// How the hash of a file is shown and named.
pub fn hexadecimal(sha256: &[u8; 32]) -> String {
    sha256.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The oldest go first. Twice as many as plugins that can be on at once.
const MAX_RECORDS: usize = 64;

/// One small file per failed component, named by its SHA-256. Another build of the compiler
/// ignores it and tries again. The folder belongs to the host, like the plugin storage; it is
/// neither the plugin tree nor the storage folder.
#[derive(Clone)]
pub struct FailureMemory(PathBuf);

impl FailureMemory {
    /// The folder is created with the first failure.
    pub fn new(folder: &Path) -> Self {
        Self(folder.to_owned())
    }

    /// Lets the next start try the file again, because the user asked for it.
    ///
    /// # Errors
    /// When the record cannot be removed.
    pub fn forget(&self, sha256: &[u8; 32]) -> io::Result<()> {
        match fs::remove_file(self.record(sha256)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    fn record(&self, sha256: &[u8; 32]) -> PathBuf {
        self.0.join(hexadecimal(sha256))
    }

    /// An unreadable or cut record counts as none: then the file is only tried once more.
    pub(crate) fn recall(&self, sha256: &[u8; 32]) -> Result<(), SandboxError> {
        let text = fs::read_to_string(self.record(sha256)).unwrap_or_default();
        let reason = text
            .strip_prefix(wire::BUILD)
            .and_then(|rest| rest.strip_suffix('\n'));
        reason.map_or(Ok(()), |reason| {
            Err(SandboxError::FailedBefore(reason.to_owned()))
        })
    }

    /// Best effort: without the record, the next start tries the file again.
    pub(crate) fn remember(&self, sha256: &[u8; 32], error: &SandboxError) {
        if is_fault_of_file(error) {
            drop(self.write(sha256, error));
        }
    }

    fn write(&self, sha256: &[u8; 32], error: &SandboxError) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        let mut records = Vec::new();
        for entry in fs::read_dir(&self.0)? {
            let entry = entry?;
            records.push((entry.metadata()?.modified()?, entry.path()));
        }
        // The newest first; one place is for the new record.
        records.sort_by(|a, b| b.cmp(a));
        for (_, old) in records.iter().skip(MAX_RECORDS - 1) {
            fs::remove_file(old)?;
        }
        fs::write(self.record(sha256), format!("{}{error}\n", wire::BUILD))
    }
}

/// Whether the same file would fail in the same way at the next start. When that is not certain,
/// it is not the file's fault.
fn is_fault_of_file(error: &SandboxError) -> bool {
    match error {
        SandboxError::Component
        | SandboxError::Interface
        | SandboxError::Structure(_)
        | SandboxError::FileLimit(_)
        | SandboxError::PreparationLimit => true,
        SandboxError::PreparationInterrupted
        | SandboxError::CompileTimeout
        | SandboxError::CompilerUnavailable
        | SandboxError::HelperUnavailable
        | SandboxError::HelperProtocol
        | SandboxError::Interpreter
        | SandboxError::File
        | SandboxError::Guest
        | SandboxError::Identity
        | SandboxError::Manifest(_)
        | SandboxError::Version
        | SandboxError::FailedBefore(_) => false,
    }
}
