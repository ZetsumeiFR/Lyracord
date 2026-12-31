//! The content of the settings file.

use std::collections::BTreeSet;

use lyracord_api::{Manifest, Permission, PluginId, SettingError, SettingKey, SettingValue};

use super::json::{self, Fields, Member};

/// The newest `schema_version` this version can write.
const SCHEMA_VERSION: u64 = 1;

/// The user's choices, to be read. Only [`SettingsStore::update`](super::SettingsStore::update)
/// can change them, through a [`SettingsEdit`](super::SettingsEdit).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    schema_version: u64,
    pub(super) active_theme: Option<String>,
    /// No two have the same id.
    plugins: Vec<PluginEntry>,
    unknown: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct PluginEntry {
    /// The id as JSON text. A later version may allow ids this one does not.
    name: String,
    pub(super) enabled: bool,
    pub(super) granted_permissions: BTreeSet<String>,
    pub(super) wasm_sha256: Option<[u8; 32]>,
    /// Which of these are known only a manifest can tell.
    pub(super) settings: Vec<Member>,
    unknown: Vec<Member>,
}

/// Why bytes are not settings.
pub(super) enum ParseError {
    Damaged {
        reason: String,
    },
    /// Intact, but of a newer schema whose shape this version cannot read.
    Newer {
        found: u64,
    },
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            active_theme: None,
            plugins: Vec::new(),
            unknown: Vec::new(),
        }
    }
}

impl PluginEntry {
    fn new(name: String) -> Self {
        Self {
            name,
            enabled: false,
            granted_permissions: BTreeSet::new(),
            wasm_sha256: None,
            settings: Vec::new(),
            unknown: Vec::new(),
        }
    }

    fn parse(member: Member) -> Result<Self, String> {
        let place = format!("plugin {}", member.name);
        let mut fields = Fields::read(place, &member.value)?;
        Ok(Self {
            name: member.name,
            enabled: fields.take("enabled", "true or false")?.unwrap_or_default(),
            granted_permissions: fields
                .take("granted_permissions", "a list of texts")?
                .unwrap_or_default(),
            settings: match fields.take_text("settings")? {
                Some(settings) => json::members(&settings)
                    .ok_or_else(|| "the settings of a plugin are not an object".to_owned())?,
                None => Vec::new(),
            },
            wasm_sha256: fields.take("wasm_sha256", "a SHA-256 digest")?,
            unknown: fields.into_unknown(),
        })
    }

    fn to_member(&self) -> Member {
        let permissions: Vec<&str> = self
            .granted_permissions
            .iter()
            .map(String::as_str)
            .collect();
        let mut members = vec![
            Member::new("enabled", self.enabled),
            Member::new("granted_permissions", permissions),
            Member {
                name: json::text("settings"),
                value: json::object(3, &self.settings),
            },
        ];
        if let Some(hash) = self.wasm_sha256 {
            members.push(Member::new("wasm_sha256", hash.to_vec()));
        }
        members.extend_from_slice(&self.unknown);
        Member {
            name: self.name.clone(),
            value: json::object(2, &members),
        }
    }

    fn is_named(&self, id: &str) -> bool {
        json::decoded(&self.name).is_some_and(|own| own == id)
    }
}

impl Settings {
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, ParseError> {
        let damaged = |reason| ParseError::Damaged { reason };
        let text = str::from_utf8(bytes).map_err(|error| damaged(error.to_string()))?;
        json::check_syntax(text).map_err(|error| damaged(error.to_string()))?;
        let mut fields = Fields::read("the file".to_owned(), text).map_err(damaged)?;
        let schema_version = fields
            .take("schema_version", "a whole number")
            .map_err(damaged)?
            .filter(|version| *version > 0)
            .ok_or_else(|| damaged("the file has no schema_version above 0".to_owned()))?;
        Self::from_fields(schema_version, fields).map_err(|reason| {
            if schema_version > SCHEMA_VERSION {
                ParseError::Newer {
                    found: schema_version,
                }
            } else {
                damaged(reason)
            }
        })
    }

    fn from_fields(schema_version: u64, mut fields: Fields) -> Result<Self, String> {
        let active_theme = fields
            .take::<Option<String>>("active_theme", "a text or null")?
            .flatten();
        let mut plugins: Vec<PluginEntry> = Vec::new();
        if let Some(text) = fields.take_text("plugins")? {
            let members =
                json::members(&text).ok_or_else(|| "plugins is not an object".to_owned())?;
            let mut names = BTreeSet::new();
            for member in members {
                let name = json::decoded(&member.name);
                if name.is_some_and(|name| !names.insert(name)) {
                    return Err(format!("plugin {} appears twice", member.name));
                }
                plugins.push(PluginEntry::parse(member)?);
            }
        }
        Ok(Self {
            schema_version,
            active_theme,
            plugins,
            unknown: fields.into_unknown(),
        })
    }

    pub(super) fn to_text(&self) -> String {
        let plugins: Vec<Member> = self.plugins.iter().map(PluginEntry::to_member).collect();
        let mut members = vec![
            Member::new("schema_version", self.schema_version),
            Member::new("active_theme", self.active_theme.clone()),
            Member {
                name: json::text("plugins"),
                value: json::object(1, &plugins),
            },
        ];
        members.extend_from_slice(&self.unknown);
        json::object(0, &members) + "\n"
    }

    pub(super) fn schema_version(&self) -> u64 {
        self.schema_version
    }

    /// Whether a newer Lyracord wrote the file. Such settings can be used but not saved.
    pub fn is_read_only(&self) -> bool {
        self.schema_version > SCHEMA_VERSION
    }

    /// `None` means Discord's own colors.
    pub fn active_theme(&self) -> Option<&str> {
        self.active_theme.as_deref()
    }

    /// Whether the user wants the plugin on. It may still be unavailable or faulted.
    pub fn is_wanted(&self, plugin: &PluginId) -> bool {
        self.entry(plugin).is_some_and(|entry| entry.enabled)
    }

    /// The permissions the user agreed to, as far as this version knows them. A third-party
    /// plugin may start only when every permission in its manifest is among them; see
    /// [`Permission`]. After a [`Recovery`](super::Recovery) this is empty for every plugin.
    pub fn granted(&self, plugin: &PluginId) -> BTreeSet<Permission> {
        self.entry(plugin)
            .into_iter()
            .flat_map(|entry| &entry.granted_permissions)
            .filter_map(|name| name.parse().ok())
            .collect()
    }

    /// The exact component for which the user last approved the permission list.
    pub fn wasm_sha256(&self, plugin: &PluginId) -> Option<[u8; 32]> {
        self.entry(plugin)?.wasm_sha256
    }

    /// The chosen value, or the schema's default when there is none.
    ///
    /// # Errors
    /// When the plugin has no such setting, or the file holds a value the schema does not allow
    /// or more than one value.
    pub fn value(
        &self,
        manifest: &Manifest,
        key: &SettingKey,
    ) -> Result<SettingValue, SettingError> {
        let spec = manifest.settings.get(key)?;
        let mut stored = self
            .entry(&manifest.id)
            .into_iter()
            .flat_map(|entry| &entry.settings)
            .filter(|member| member.is_named(key.as_str()));
        let Some(member) = stored.next() else {
            return Ok(spec.default_value());
        };
        if stored.next().is_some() {
            return Err(SettingError::Repeated { key: key.clone() });
        }
        let value = scalar(&member.value).ok_or_else(|| spec.wrong_type())?;
        spec.check(&value)?;
        Ok(value)
    }

    /// Takes back every permission of every plugin and returns the plugins that had some, by
    /// their names in the file.
    pub(super) fn withdraw_all_permissions(&mut self) -> BTreeSet<String> {
        self.plugins
            .iter_mut()
            .filter_map(|entry| {
                let granted = std::mem::take(&mut entry.granted_permissions);
                let approved = entry.wasm_sha256.take().is_some();
                (approved || !granted.is_empty())
                    .then(|| json::decoded(&entry.name).unwrap_or_else(|| entry.name.clone()))
            })
            .collect()
    }

    fn entry(&self, plugin: &PluginId) -> Option<&PluginEntry> {
        self.plugins
            .iter()
            .find(|entry| entry.is_named(plugin.as_str()))
    }

    /// The plugin's entry, which is added when there is none.
    pub(super) fn entry_mut(&mut self, plugin: &PluginId) -> &mut PluginEntry {
        let index = self
            .plugins
            .iter()
            .position(|entry| entry.is_named(plugin.as_str()))
            .unwrap_or_else(|| {
                self.plugins
                    .push(PluginEntry::new(json::text(plugin.as_str())));
                self.plugins.len() - 1
            });
        &mut self.plugins[index]
    }
}

fn scalar(text: &str) -> Option<SettingValue> {
    match text.as_bytes().first()? {
        b't' | b'f' => serde_json::from_str(text).ok().map(SettingValue::Bool),
        b'"' => json::decoded(text).map(SettingValue::Text),
        _ => serde_json::from_str(text).ok().map(SettingValue::Integer),
    }
}
