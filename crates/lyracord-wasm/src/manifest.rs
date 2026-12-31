//! What `plugin.toml` says.
use crate::{ManifestProblem, SandboxError};
use lyracord_api::{
    ChoiceOption, Manifest, Permission, PluginId, SettingKind, SettingSpec, SettingsSchema, SiteId,
};
use serde::Deserialize;
use std::collections::BTreeSet;
use std::fmt::Display;

/// The version of the plugin contract that this sandbox offers.
pub const API_VERSION: &str = "1.0.0";

/// Read before everything else, so that a plugin for a later version is told so and not that
/// its fields are unknown.
#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct Header {
    api_version: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Description {
    #[serde(rename = "api-version")]
    _api_version: String,
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    authors: Vec<String>,
    permissions: Vec<String>,
    #[serde(default)]
    required_sites: Vec<String>,
    #[serde(default)]
    settings: Vec<Setting>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Setting {
    key: String,
    label: String,
    #[serde(default)]
    description: String,
    default: toml::Value,
    min: Option<i64>,
    max: Option<i64>,
    options: Option<Vec<Choice>>,
    #[serde(default)]
    needs_restart: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    value: String,
    label: String,
}

fn problem(text: impl Display) -> SandboxError {
    SandboxError::Manifest(ManifestProblem::new(text.to_string()))
}

/// Reads the text of a `plugin.toml`.
///
/// # Errors
/// [`SandboxError::Version`] for another version of the contract, or
/// [`SandboxError::Manifest`], whose source tells the author what is wrong.
pub fn parse_manifest(text: &str) -> Result<Manifest, SandboxError> {
    if toml::from_str::<Header>(text).map_err(problem)?.api_version != API_VERSION {
        return Err(SandboxError::Version);
    }
    toml::from_str::<Description>(text)
        .map_err(problem)?
        .manifest()
}

impl Description {
    fn manifest(self) -> Result<Manifest, SandboxError> {
        let id: PluginId = self.id.parse().map_err(problem)?;
        let (permissions, mut optional_sites) = permissions(&self.permissions)?;
        let mut required_sites = BTreeSet::new();
        for name in &self.required_sites {
            let site: SiteId = name.parse().map_err(problem)?;
            if !optional_sites.remove(&site) {
                return Err(problem(if required_sites.contains(&site) {
                    format!("the required site {site} is listed twice")
                } else {
                    format!("the site {site} is required, but no permission uses it")
                }));
            }
            required_sites.insert(site);
        }
        let specs = self
            .settings
            .into_iter()
            .map(Setting::spec)
            .collect::<Result<_, _>>()?;
        Ok(Manifest {
            id,
            name: self.name,
            version: self
                .version
                .parse()
                .map_err(|error| problem(format!("version {:?}: {error}", self.version)))?,
            description: self.description,
            authors: self.authors,
            permissions,
            required_sites,
            optional_sites,
            settings: SettingsSchema::new(specs).map_err(problem)?,
        })
    }
}

/// The permissions, and the sites where their events happen.
fn permissions(names: &[String]) -> Result<(BTreeSet<Permission>, BTreeSet<SiteId>), SandboxError> {
    let mut permissions = BTreeSet::new();
    let mut sites = BTreeSet::new();
    for name in names {
        let permission: Permission = name.parse().map_err(problem)?;
        if !permissions.insert(permission) {
            return Err(problem(format!(
                "the permission {permission} is listed twice"
            )));
        }
        match permission {
            Permission::MessageSend | Permission::MessageEdit => {
                sites.insert(SiteId::MessageSend);
            }
            Permission::UploadName => {
                sites.insert(SiteId::UploadName);
            }
            Permission::Typing => {
                sites.insert(SiteId::Typing);
            }
            Permission::Telemetry => {
                return Err(problem(
                    "the permission telemetry is only for plugins that are part of Lyracord",
                ));
            }
            Permission::Storage => {}
        }
    }
    Ok((permissions, sites))
}

impl Setting {
    fn spec(self) -> Result<SettingSpec, SandboxError> {
        let key = self.key.parse().map_err(problem)?;
        let kind = match (self.default, self.min, self.max, self.options) {
            (toml::Value::Boolean(default), None, None, None) => SettingKind::Bool { default },
            (toml::Value::Integer(default), min, max, None) => SettingKind::Integer {
                default,
                min: min.unwrap_or(i64::MIN),
                max: max.unwrap_or(i64::MAX),
            },
            (toml::Value::String(default), None, None, None) => SettingKind::Text { default },
            (toml::Value::String(default), None, None, Some(options)) => SettingKind::Choice {
                default,
                options: options
                    .into_iter()
                    .map(|Choice { value, label }| ChoiceOption { value, label })
                    .collect(),
            },
            _ => {
                return Err(problem(format!(
                    "setting {key} needs a default that is true or false, a whole number \
                     (min and max are allowed), or a text (options are allowed)"
                )));
            }
        };
        Ok(SettingSpec {
            key,
            label: self.label,
            description: self.description,
            kind,
            needs_restart: self.needs_restart,
        })
    }
}
