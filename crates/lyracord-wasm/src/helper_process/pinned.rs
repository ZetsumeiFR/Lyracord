use crate::SandboxError;
use rustix::fs::{Mode, OFlags, open};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
};

/// Only the bytes whose digest was pinned when the client built get a plugin to compile. On
/// Linux no pathname is opened again: a sealed copy runs. macOS can only start a path, so
/// there `Unconfirmed` compares the running process with these bytes before it gets input.
pub(crate) struct Program {
    #[cfg(target_os = "linux")]
    image: File,
    #[cfg(target_os = "macos")]
    image: Vec<u8>,
    #[cfg(target_os = "macos")]
    identity: super::identity::CodeHash,
    #[cfg(target_os = "macos")]
    installed: (std::path::PathBuf, Version),
}

/// Tells a file that was written again or replaced from the one that was opened.
#[cfg(target_os = "macos")]
#[derive(PartialEq)]
struct Version {
    file: (u64, u64),
    changed: (i64, i64),
}

#[cfg(target_os = "macos")]
impl Version {
    fn of(meta: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            file: (meta.dev(), meta.ino()),
            changed: (meta.ctime(), meta.ctime_nsec()),
        }
    }
}
impl Program {
    pub(crate) fn open(path: &Path) -> Result<Self, SandboxError> {
        Self::pin(path).map_err(|_| SandboxError::HelperUnavailable)
    }
    pub(super) fn launch(&self) -> Result<super::Launch, SandboxError> {
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            Ok(
                std::process::Command::new(format!("/proc/self/fd/{}", self.image.as_raw_fd()))
                    .into(),
            )
        }
        #[cfg(target_os = "macos")]
        {
            // Darwin has no Linux-style sealed exec fd. So the installed file runs, and
            // `Unconfirmed` checks afterwards what really runs. Darwin scans every new
            // path once, which takes long when the system is busy; this path is scanned
            // only at the first start.
            let (path, version) = &self.installed;
            if std::fs::symlink_metadata(path).is_ok_and(|now| Version::of(&now) == *version) {
                return Ok(super::Launch {
                    cmd: std::process::Command::new(path),
                    unconfirmed: Some(super::platform::Unconfirmed {
                        directory: None,
                        identity: self.identity,
                    }),
                });
            }
            // An update replaced the file while this client runs. Materialize the
            // authenticated, code-signed bytes in a fresh private directory.
            let private = tempfile::Builder::new()
                .prefix(&format!("{COPY}{}-", std::process::id()))
                .permissions(std::fs::Permissions::from_mode(0o700))
                .tempdir_in("/private/tmp")
                .map_err(|_| SandboxError::HelperUnavailable)?;
            let path = private.path().join("lyracord-wasm-compiler");
            let mut image = File::create_new(&path).map_err(|_| SandboxError::HelperUnavailable)?;
            image
                .write_all(&self.image)
                .and_then(|_| image.set_permissions(std::fs::Permissions::from_mode(0o500)))
                .map_err(|_| SandboxError::HelperUnavailable)?;
            drop(image);
            Ok(super::Launch {
                cmd: std::process::Command::new(path),
                unconfirmed: Some(super::platform::Unconfirmed {
                    directory: Some(private),
                    identity: self.identity,
                }),
            })
        }
    }
    fn pin(path: &Path) -> std::io::Result<Self> {
        let invalid = || std::io::ErrorKind::PermissionDenied;
        if !path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c.as_os_str().to_str(), Some("plugins" | "storage")))
            || std::fs::canonicalize(path)? != path
        {
            return Err(invalid().into());
        }
        let mut src = File::from(open(
            path,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )?);
        let meta = src.metadata()?;
        if !meta.is_file() || meta.permissions().mode() & 0o111 == 0 || meta.len() > 64 << 20 {
            return Err(invalid().into());
        }
        #[cfg(target_os = "linux")]
        let mut image = File::from(rustix::fs::memfd_create(
            "lyracord-compiler",
            rustix::fs::MemfdFlags::CLOEXEC | rustix::fs::MemfdFlags::ALLOW_SEALING,
        )?);
        #[cfg(target_os = "macos")]
        let mut image = Vec::new();
        let mut hash = Sha256::new();
        let mut buf = [0u8; 65536];
        let mut len = 0;
        loop {
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            len += n;
            if len > 64 << 20 {
                return Err(invalid().into());
            }
            hash.update(&buf[..n]);
            image.write_all(&buf[..n])?;
        }
        if hash.finalize().as_slice() != include_bytes!(concat!(env!("OUT_DIR"), "/helper.sha256"))
        {
            return Err(invalid().into());
        }
        #[cfg(target_os = "linux")]
        {
            use rustix::fs::{SealFlags, fcntl_add_seals};
            image.set_permissions(std::fs::Permissions::from_mode(0o500))?;
            fcntl_add_seals(
                &image,
                SealFlags::WRITE | SealFlags::GROW | SealFlags::SHRINK | SealFlags::SEAL,
            )?;
        }
        #[cfg(target_os = "macos")]
        let identity = super::identity::of_file(&image).ok_or_else(invalid)?;
        #[cfg(target_os = "macos")]
        remove_abandoned_copies();
        Ok(Self {
            image,
            #[cfg(target_os = "macos")]
            identity,
            #[cfg(target_os = "macos")]
            installed: (path.to_owned(), Version::of(&meta)),
        })
    }
}

/// The start of a private folder's name; the client's process id follows.
#[cfg(target_os = "macos")]
const COPY: &str = "lyracord-helper-";

/// A client that was killed in the moment of starting a helper leaves its copy. Best effort:
/// what stays is a folder that nobody uses.
#[cfg(target_os = "macos")]
fn remove_abandoned_copies() {
    use rustix::process::{Pid, geteuid, test_kill_process};
    use std::os::unix::fs::MetadataExt;
    for entry in std::fs::read_dir("/private/tmp")
        .into_iter()
        .flatten()
        .flatten()
    {
        let name = entry.file_name();
        let client = name
            .to_str()
            .and_then(|name| name.strip_prefix(COPY)?.split('-').next()?.parse().ok())
            .and_then(Pid::from_raw);
        // Does not follow a link.
        let is_ours = entry
            .metadata()
            .is_ok_and(|one| one.is_dir() && one.uid() == geteuid().as_raw());
        if is_ours
            && client.is_some_and(|pid| test_kill_process(pid) == Err(rustix::io::Errno::SRCH))
        {
            drop(std::fs::remove_dir_all(entry.path()));
        }
    }
}
