use crate::{ComponentPlugin, Sandbox, SandboxError};
use lyracord_api::{
    Manifest, Permission, PluginId, SettingKind, SettingSpec, SettingsSchema, SiteId,
};
use rustix::fs::{Dir, Mode, OFlags, open, openat};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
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
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Description {
    api_version: String,
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    authors: Vec<String>,
    permissions: Vec<String>,
    #[serde(default)]
    settings: Vec<Setting>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setting {
    key: String,
    label: String,
    #[serde(default)]
    description: String,
    default: toml::Value,
}

impl Description {
    fn manifest(self, folder: &str) -> Result<Manifest, SandboxError> {
        let invalid = || SandboxError::Manifest;
        if self.api_version != "1.0.0" {
            return Err(SandboxError::Version);
        }
        if self.id != folder {
            return Err(SandboxError::Identity);
        }
        let id = self.id.parse().map_err(|_| invalid())?;
        let mut permissions = BTreeSet::new();
        let mut optional_sites = BTreeSet::new();
        for item in self.permissions {
            let p = item.parse().map_err(|_| invalid())?;
            if !permissions.insert(p) {
                return Err(invalid());
            }
            match p {
                Permission::MessageSend | Permission::MessageEdit => {
                    optional_sites.insert(SiteId::MessageSend);
                }
                Permission::UploadName => {
                    optional_sites.insert(SiteId::UploadName);
                }
                Permission::Typing => {
                    optional_sites.insert(SiteId::Typing);
                }
                Permission::Telemetry => return Err(invalid()),
                Permission::Storage => {}
            }
        }
        let mut specs = Vec::new();
        for s in self.settings {
            let kind = match s.default {
                toml::Value::String(default) => SettingKind::Text { default },
                toml::Value::Integer(default) => SettingKind::Integer {
                    default,
                    min: i64::MIN,
                    max: i64::MAX,
                },
                toml::Value::Boolean(default) => SettingKind::Bool { default },
                _ => return Err(invalid()),
            };
            specs.push(SettingSpec {
                key: s.key.parse().map_err(|_| invalid())?,
                label: s.label,
                description: s.description,
                kind,
                needs_restart: false,
            });
        }
        Ok(Manifest {
            id,
            name: self.name,
            version: self.version.parse().map_err(|_| invalid())?,
            description: self.description,
            authors: self.authors,
            permissions,
            required_sites: BTreeSet::new(),
            optional_sites,
            settings: SettingsSchema::new(specs).map_err(|_| invalid())?,
        })
    }
}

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
        let raw = bytes(&dir, "plugin.toml", 16 * 1024)?;
        let text = str::from_utf8(&raw).map_err(|_| SandboxError::Manifest)?;
        #[derive(Deserialize)]
        struct VersionHeader {
            #[serde(rename = "api-version")]
            api: String,
        }
        if toml::from_str::<VersionHeader>(text)
            .map_err(|_| SandboxError::Manifest)?
            .api
            != "1.0.0"
        {
            return Err(SandboxError::Version);
        }
        let manifest = toml::from_str::<Description>(text)
            .map_err(|_| SandboxError::Manifest)?
            .manifest(name)?;
        let wasm = bytes(&dir, "plugin.wasm", crate::COMPONENT_BYTES)?;
        Ok(ComponentPlugin::candidate(
            self.clone(),
            manifest,
            Sha256::digest(&wasm).into(),
            text.to_owned(),
            wasm,
        ))
    }
}
