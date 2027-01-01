//! Which built-in plugins are on, and their settings. Works without the client: a running one reads the
//! file again when it changed.

use std::fmt::Write;

use lyracord_api::{Manifest, PluginId, SettingError, SettingKey, SettingKind, SettingValue};
use lyracord_core::paths::{Paths, PathsError};
use lyracord_core::settings::{Settings, SettingsError, SettingsStore};
use lyracord_plugins::jiff;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Failure {
    #[error(transparent)]
    Paths(#[from] PathsError),
    #[error("there is no plugin {0}; `lyracord plugin list` shows all")]
    NoPlugin(PluginId),
    #[error("{0} is installed, but plugins of other authors cannot be turned on yet")]
    NotYet(PluginId),
    #[error(transparent)]
    Value(#[from] SettingError),
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

fn manifests() -> Vec<Manifest> {
    // Neither is used: no plugin is started here.
    lyracord_plugins::all(|| Box::new(jiff::ZonedDateTime::now), || Box::new(|| 0))
        .iter()
        .map(|plugin| plugin.manifest().clone())
        .collect()
}

fn manifest(id: &PluginId) -> Result<Manifest, Failure> {
    let built_in = manifests().into_iter().find(|manifest| manifest.id == *id);
    if let Some(manifest) = built_in {
        return Ok(manifest);
    }
    // The folder of a plugin has its name.
    let is_installed = Paths::from_env()?.plugins().join(id.as_str()).is_dir();
    Err(if is_installed {
        Failure::NotYet(id.clone())
    } else {
        Failure::NoPlugin(id.clone())
    })
}

fn store() -> Result<SettingsStore, Failure> {
    Ok(SettingsStore::new(Paths::from_env()?.config))
}

pub fn list() -> Result<String, Failure> {
    let loaded = store()?.load()?;
    if let Some(recovery) = &loaded.recovery {
        eprintln!("note: {recovery}");
    }
    Ok(manifests()
        .iter()
        .map(|manifest| describe(manifest, &loaded.settings))
        .collect())
}

fn describe(manifest: &Manifest, settings: &Settings) -> String {
    let is_on = if settings.is_wanted(&manifest.id) {
        "on"
    } else {
        "off"
    };
    let mut text = format!(
        "{:<22}{is_on:<5}{}\n",
        manifest.id.as_str(),
        manifest.description
    );
    for spec in manifest.settings.specs() {
        let value = match settings.value(manifest, &spec.key) {
            Ok(SettingValue::Bool(value)) => value.to_string(),
            Ok(SettingValue::Integer(value)) => value.to_string(),
            Ok(SettingValue::Text(value)) => format!("{value:?}"),
            Err(error) => format!("({error})"),
        };
        let choices = match &spec.kind {
            SettingKind::Choice { options, .. } => {
                let options: Vec<_> = options.iter().map(|option| option.value.as_str()).collect();
                format!(" ({})", options.join(", "))
            }
            SettingKind::Integer { min, max, .. } => format!(" ({min} to {max})"),
            SettingKind::Bool { .. } | SettingKind::Text { .. } => String::new(),
        };
        // Writing to a text cannot fail.
        let _ = writeln!(text, "    {} = {value}{choices}  {}", spec.key, spec.label);
    }
    text
}

pub fn switch(id: &PluginId, wanted: bool) -> Result<String, Failure> {
    let manifest = manifest(id)?;
    store()?.update(|edit| {
        edit.set_wanted(id, wanted);
        Ok(())
    })?;
    let state = if wanted { "on" } else { "off" };
    Ok(format!("{} is {state}\n", manifest.name))
}

pub fn set(id: &PluginId, key: &SettingKey, text: &str) -> Result<String, Failure> {
    let manifest = manifest(id)?;
    let spec = manifest.settings.get(key)?;
    let value = match spec.kind {
        SettingKind::Bool { .. } => text.parse().ok().map(SettingValue::Bool),
        SettingKind::Integer { .. } => text.parse().ok().map(SettingValue::Integer),
        SettingKind::Text { .. } | SettingKind::Choice { .. } => {
            Some(SettingValue::Text(text.to_owned()))
        }
    };
    let value = value.ok_or_else(|| spec.wrong_type())?;
    store()?.update(|edit| edit.set_value(&manifest, key, value))?;
    Ok(format!("{key} of {} is saved\n", manifest.name))
}
