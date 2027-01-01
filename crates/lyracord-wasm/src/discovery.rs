use crate::{ComponentPlugin, ManifestProblem, Sandbox, SandboxError, parse_manifest};
use lyracord_api::{Manifest, PluginId};
use rustix::fs::{Dir, Mode, OFlags, open, openat};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::{
    sync::mpsc::{self, Receiver},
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

/// The two files of a plugin, read and checked as far as that goes without running anything.
pub struct PluginFiles {
    pub(crate) manifest: Manifest,
    pub(crate) sha256: [u8; 32],
    pub(crate) text: String,
    pub(crate) wasm: Vec<u8>,
}

impl PluginFiles {
    /// Reads the folder of the plugin `id` in the folder `plugins`.
    ///
    /// # Errors
    /// Those with which the client refuses the same files.
    pub fn open(plugins: &Path, id: &PluginId) -> Result<Self, SandboxError> {
        let root = open(plugins, DIR, Mode::empty()).map_err(|_| SandboxError::File)?;
        Self::load(&File::from(root), id)
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Of `plugin.wasm`. Consent is given for it.
    pub fn sha256(&self) -> [u8; 32] {
        self.sha256
    }

    fn load(root: &File, id: &PluginId) -> Result<Self, SandboxError> {
        let dir = openat(root, id.as_str(), DIR, Mode::empty()).map_err(|_| SandboxError::File)?;
        let files = Self::read(&File::from(dir))?;
        if files.manifest.id == *id {
            Ok(files)
        } else {
            Err(SandboxError::Identity)
        }
    }

    fn read(dir: &File) -> Result<Self, SandboxError> {
        let raw = bytes(dir, "plugin.toml", 16 * 1024)?;
        let text = str::from_utf8(&raw)
            .map_err(|error| SandboxError::Manifest(ManifestProblem::new(error.to_string())))?;
        let manifest = parse_manifest(text)?;
        let wasm = bytes(dir, "plugin.wasm", crate::COMPONENT_BYTES)?;
        Ok(Self {
            manifest,
            sha256: Sha256::digest(&wasm).into(),
            text: text.to_owned(),
            wasm,
        })
    }
}

/// One entry of the folder `plugins`. Only valid plugin IDs are retained for diagnostic display.
pub type Installed = (Option<PluginId>, Result<PluginFiles, SandboxError>);

/// Reads the folder `plugins` entry by entry, except for the plugins in `known`, until `each`
/// returns false. Without the folder there are none.
///
/// # Errors
/// When the folder itself cannot be read.
pub fn installed(
    plugins: &Path,
    known: &BTreeSet<PluginId>,
    mut each: impl FnMut(Installed) -> bool,
) -> Result<(), SandboxError> {
    let root = match open(plugins, DIR, Mode::empty()) {
        Ok(fd) => File::from(fd),
        Err(rustix::io::Errno::NOENT) => return Ok(()),
        Err(_) => return Err(SandboxError::File),
    };
    for entry in Dir::read_from(&root).map_err(|_| SandboxError::File)? {
        let found = match &entry {
            Err(_) => (None, Err(SandboxError::File)),
            Ok(entry) if matches!(entry.file_name().to_bytes(), b"." | b"..") => continue,
            Ok(entry) => {
                let name = entry.file_name().to_str().ok();
                match name.and_then(|name| name.parse::<PluginId>().ok()) {
                    Some(id) if known.contains(&id) => continue,
                    Some(id) => {
                        let files = PluginFiles::load(&root, &id);
                        (Some(id), files)
                    }
                    None => (None, Err(SandboxError::Identity)),
                }
            }
        };
        if !each(found) {
            break;
        }
    }
    Ok(())
}

/// One result per entry, as for [`installed`].
pub type Discovery = Receiver<(Option<PluginId>, Result<ComponentPlugin, SandboxError>)>;

impl Sandbox {
    /// One metadata result at a time; no compiler or guest runs during discovery.
    pub fn discover(&self, plugins: PathBuf) -> std::io::Result<Discovery> {
        self.discover_others(plugins, BTreeSet::new())
    }

    /// Like [`discover`](Self::discover), without reading the plugins in `known` again.
    pub fn discover_others(
        &self,
        plugins: PathBuf,
        known: BTreeSet<PluginId>,
    ) -> std::io::Result<Discovery> {
        let sandbox = self.clone();
        let (send, results) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("lyracord-plugin-loader".into())
            .spawn(move || {
                let scanned = installed(&plugins, &known, |(id, files)| {
                    let found = files.map(|files| sandbox.component(files));
                    send.send((id, found)).is_ok()
                });
                if let Err(error) = scanned {
                    drop(send.send((None, Err(error))));
                }
            })?;
        Ok(results)
    }

    /// Reads one plugin by the rules of [`discover`](Self::discover), except that its folder
    /// can have any name. For the author's own check; nothing runs yet.
    ///
    /// # Errors
    /// Those with which the client refuses the same files.
    pub fn candidate(&self, folder: &Path) -> Result<ComponentPlugin, SandboxError> {
        let dir = open(folder, DIR, Mode::empty()).map_err(|_| SandboxError::File)?;
        PluginFiles::read(&File::from(dir)).map(|files| self.component(files))
    }

    fn component(&self, files: PluginFiles) -> ComponentPlugin {
        ComponentPlugin::candidate(self.clone(), files)
    }
}
