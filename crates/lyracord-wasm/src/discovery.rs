use crate::{ComponentPlugin, ManifestProblem, Sandbox, SandboxError, parse_manifest};
use lyracord_api::PluginId;
use rustix::fs::{Dir, Mode, OFlags, open, openat};
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::{
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
};

const DIR: OFlags = OFlags::DIRECTORY
    .union(OFlags::CLOEXEC)
    .union(OFlags::RDONLY)
    .union(OFlags::NOFOLLOW);

fn bytes(dir: &File, name: &str, max: usize) -> Result<Vec<u8>, SandboxError> {
    let file = File::from(
        openat(
            dir,
            name,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .map_err(|_| SandboxError::File)?,
    );
    let meta = file.metadata().map_err(|_| SandboxError::File)?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(SandboxError::File);
    }
    if meta.len() > max as u64 {
        return Err(SandboxError::FileLimit(max));
    }
    let mut result = Vec::new();
    file.take(max as u64 + 1)
        .read_to_end(&mut result)
        .map_err(|_| SandboxError::File)?;
    if result.len() > max {
        return Err(SandboxError::FileLimit(max));
    }
    Ok(result)
}

/// One result per entry. Only valid plugin IDs are retained for diagnostic display.
pub type Discovery = Receiver<(Option<PluginId>, Result<ComponentPlugin, SandboxError>)>;
type Sender = SyncSender<(Option<PluginId>, Result<ComponentPlugin, SandboxError>)>;

impl Sandbox {
    /// One metadata result at a time; no compiler or guest runs during discovery.
    pub fn discover(&self, plugins: PathBuf) -> std::io::Result<Discovery> {
        let sandbox = self.clone();
        let (send, results) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("lyracord-plugin-loader".into())
            .spawn(move || {
                if let Err(error) = sandbox.scan(&plugins, &send) {
                    drop(send.send((None, Err(error))));
                }
            })?;
        Ok(results)
    }

    fn scan(&self, path: &Path, send: &Sender) -> Result<(), SandboxError> {
        let root = match open(path, DIR, Mode::empty()) {
            Ok(fd) => File::from(fd),
            Err(rustix::io::Errno::NOENT) => return Ok(()),
            Err(_) => return Err(SandboxError::File),
        };
        let entries = Dir::read_from(&root).map_err(|_| SandboxError::File)?;
        for entry in entries {
            let Ok(entry) = entry else {
                if send.send((None, Err(SandboxError::File))).is_err() {
                    break;
                }
                continue;
            };
            let Ok(name) = entry.file_name().to_str() else {
                if send.send((None, Err(SandboxError::Identity))).is_err() {
                    break;
                }
                continue;
            };
            if matches!(name, "." | "..") {
                continue;
            }
            let Ok(id) = name.parse::<PluginId>() else {
                if send.send((None, Err(SandboxError::Identity))).is_err() {
                    break;
                }
                continue;
            };
            if send.send((Some(id), self.load(&root, name))).is_err() {
                break;
            }
        }
        Ok(())
    }

    fn load(&self, root: &File, name: &str) -> Result<ComponentPlugin, SandboxError> {
        let dir =
            File::from(openat(root, name, DIR, Mode::empty()).map_err(|_| SandboxError::File)?);
        let candidate = self.read(&dir)?;
        if candidate.manifest().id.as_str() == name {
            Ok(candidate)
        } else {
            Err(SandboxError::Identity)
        }
    }

    /// Reads one plugin by the rules of [`discover`](Self::discover), except that its folder
    /// can have any name. For the author's own check; nothing runs yet.
    ///
    /// # Errors
    /// Those with which the client refuses the same files.
    pub fn candidate(&self, folder: &Path) -> Result<ComponentPlugin, SandboxError> {
        let dir = open(folder, DIR, Mode::empty()).map_err(|_| SandboxError::File)?;
        self.read(&File::from(dir))
    }

    fn read(&self, dir: &File) -> Result<ComponentPlugin, SandboxError> {
        let raw = bytes(dir, "plugin.toml", 16 * 1024)?;
        let text = str::from_utf8(&raw)
            .map_err(|error| SandboxError::Manifest(ManifestProblem::new(error.to_string())))?;
        let manifest = parse_manifest(text)?;
        let wasm = bytes(dir, "plugin.wasm", crate::COMPONENT_BYTES)?;
        Ok(ComponentPlugin::candidate(
            self.clone(),
            manifest,
            Sha256::digest(&wasm).into(),
            text.to_owned(),
            wasm,
        ))
    }
}
