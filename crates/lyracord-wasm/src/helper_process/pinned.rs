use crate::SandboxError;
use rustix::fs::{Mode, OFlags, open};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
};

/// No source pathname is reopened for execution. The only runnable copy
/// contains exactly the bytes whose digest was pinned when the client built.
pub(crate) struct Program {
    #[cfg(target_os = "linux")]
    image: File,
    #[cfg(target_os = "macos")]
    image: Vec<u8>,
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
            // Darwin has no Linux-style sealed exec fd. Materialize the
            // authenticated, code-signed bytes in a fresh private directory
            // and unlink at successful exec, before giving the child input.
            let private = tempfile::Builder::new()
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
                _directory: Some(private),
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
        Ok(Self { image })
    }
}
