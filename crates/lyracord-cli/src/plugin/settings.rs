//! Which plugins are on, and their settings. Works without the client: a running one reads the file again
//! when it changed.

use std::collections::BTreeSet;
use std::{fs, io};

use lyracord_api::{
    Manifest, PluginId, SettingError, SettingKey, SettingKind, SettingSpec, SettingValue,
};
use lyracord_core::paths::{Paths, PathsError};
use lyracord_core::settings::{Settings, SettingsError, SettingsStore};
use lyracord_plugins::jiff;
use lyracord_wasm::{FailureMemory, PluginFiles, clean, installed, quoted};
use thiserror::Error;

use super::consent::{self, Refusal};
use super::{page, running};

#[derive(Debug, Error)]
pub enum Failure {
    #[error(transparent)]
    Paths(#[from] PathsError),
    #[error(
        "there is no plugin {0}. `lyracord plugin list` shows all; a new one belongs into the folder {1}"
    )]
    NoPlugin(PluginId, String),
    #[error("the plugin {0} cannot be used: {1}")]
    Broken(PluginId, String),
    /// The client refuses these ids by the same function.
    #[error(
        "the plugin {0} cannot be used: its id belongs to a plugin of Lyracord. Tell its author to \
         choose another one"
    )]
    Reserved(PluginId),
    #[error("{0} is part of Lyracord and needs no --accept")]
    NothingToAccept(PluginId),
    #[error(transparent)]
    Consent(#[from] Refusal),
    #[error("the record of an earlier failure cannot be removed")]
    Record(#[source] io::Error),
    #[error(transparent)]
    Value(#[from] SettingError),
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

enum Found {
    BuiltIn(Manifest),
    ThirdParty(PluginFiles),
}

impl Found {
    fn manifest(&self) -> &Manifest {
        match self {
            Self::BuiltIn(manifest) => manifest,
            Self::ThirdParty(files) => files.manifest(),
        }
    }

    /// For a sentence. The name of a third-party plugin could be one.
    fn name(&self) -> &str {
        match self {
            Self::BuiltIn(manifest) => &manifest.name,
            Self::ThirdParty(files) => files.manifest().id.as_str(),
        }
    }
}

fn manifests() -> Vec<Manifest> {
    // Neither is used: no plugin is started here.
    lyracord_plugins::all(|| Box::new(jiff::ZonedDateTime::now), || Box::new(|| 0))
        .iter()
        .map(|plugin| plugin.manifest().clone())
        .collect()
}

fn find(paths: &Paths, id: &PluginId) -> Result<Found, Failure> {
    let built_in = manifests().into_iter().find(|manifest| manifest.id == *id);
    if let Some(manifest) = built_in {
        return Ok(Found::BuiltIn(manifest));
    }
    // The folder of a plugin has its name.
    let folder = paths.plugins();
    if fs::symlink_metadata(folder.join(id.as_str())).is_err() {
        return Err(Failure::NoPlugin(id.clone(), folder.display().to_string()));
    }
    if lyracord_plugins::is_built_in(id) {
        return Err(Failure::Reserved(id.clone()));
    }
    PluginFiles::open(&folder, id)
        .map(Found::ThirdParty)
        .map_err(|error| Failure::Broken(id.clone(), error.with_next_step()))
}

fn store(paths: &Paths) -> SettingsStore {
    SettingsStore::new(&paths.config)
}

pub fn list() -> Result<String, Failure> {
    let paths = Paths::from_env()?;
    let loaded = store(&paths).load()?;
    if let Some(recovery) = &loaded.recovery {
        eprintln!("note: {recovery}");
    }
    let mut text: String = manifests()
        .iter()
        .map(|manifest| describe(manifest, &loaded.settings))
        .collect();
    let mut others = Vec::new();
    let found = installed(&paths.plugins(), &BTreeSet::new(), |(id, result)| {
        let name = id.as_ref().map_or("(a folder)", PluginId::as_str);
        let line = match (&id, result) {
            (Some(id), _) if lyracord_plugins::is_built_in(id) => {
                format!("{name:<22}its id belongs to a plugin of Lyracord, so it cannot be used\n")
            }
            (_, Ok(files)) => describe_foreign(&files, &loaded.settings),
            (_, Err(error)) => {
                let reason = clean(&error.with_next_step());
                format!("{name:<22}cannot be used: {reason}\n")
            }
        };
        others.push(line);
        true
    });
    if let Err(error) = found {
        others.push(format!(
            "the folder cannot be used: {}\n",
            error.with_next_step()
        ));
    }
    if !others.is_empty() {
        others.sort();
        text += "\nFrom other authors:\n";
        text += &others.concat();
    }
    Ok(text)
}

fn state(manifest: &Manifest, settings: &Settings) -> &'static str {
    if settings.is_wanted(&manifest.id) {
        "on"
    } else {
        "off"
    }
}

/// More than anybody reads, and an end to a list that a plugin fills.
const LONGEST_VALUE: usize = 1000;

/// A setting with its value, and the values that it can have. `shown` is how a text of the plugin is shown.
fn setting(
    spec: &SettingSpec,
    value: Result<SettingValue, SettingError>,
    shown: impl Fn(&str) -> String,
) -> String {
    let value = match value {
        Ok(SettingValue::Bool(value)) => value.to_string(),
        Ok(SettingValue::Integer(value)) => value.to_string(),
        Ok(SettingValue::Text(value)) => quoted(&value, LONGEST_VALUE),
        Err(error) => format!("({error})"),
    };
    let choices = match &spec.kind {
        SettingKind::Choice { options, .. } => {
            let options: Vec<_> = options.iter().map(|option| shown(&option.value)).collect();
            format!(" ({})", options.join(", "))
        }
        SettingKind::Integer { min, max, .. } => format!(" ({min} to {max})"),
        SettingKind::Bool { .. } | SettingKind::Text { .. } => String::new(),
    };
    format!("{} = {value}{choices}  {}", spec.key, shown(&spec.label))
}

fn describe(manifest: &Manifest, settings: &Settings) -> String {
    let mut text = format!(
        "{:<22}{:<5}{}\n",
        manifest.id.as_str(),
        state(manifest, settings),
        manifest.description
    );
    for spec in manifest.settings.specs() {
        let value = settings.value(manifest, &spec.key);
        text += &format!("    {}\n", setting(spec, value, str::to_owned));
    }
    text
}

fn describe_foreign(files: &PluginFiles, settings: &Settings) -> String {
    let manifest = files.manifest();
    let id = manifest.id.as_str();
    let mut text = format!("{id:<21} {}\n", state(manifest, settings));
    if !manifest.description.is_empty() {
        text += &page::foreign("    About  ", &quoted(&manifest.description, 300));
    }
    if !consent::is_given(files, settings) {
        text += &format!("    needs your consent: lyracord plugin enable {id}\n");
    }
    for spec in manifest.settings.specs() {
        let value = settings.value(manifest, &spec.key);
        let line = setting(spec, value, |text| quoted(text, 60));
        text += &page::foreign("    ", &line);
    }
    text
}

pub fn enable(id: &PluginId, accepted: Option<&str>) -> Result<String, Failure> {
    let paths = Paths::from_env()?;
    let files = match find(&paths, id)? {
        Found::BuiltIn(_) if accepted.is_some() => {
            return Err(Failure::NothingToAccept(id.clone()));
        }
        Found::BuiltIn(manifest) => {
            store(&paths).update(|edit| {
                edit.set_wanted(id, true);
                Ok(())
            })?;
            return Ok(format!("{} is on\n", manifest.name));
        }
        Found::ThirdParty(files) => files,
    };
    let (manifest, sha256) = (files.manifest(), files.sha256());
    let settings = store(&paths).load()?.settings;
    let is_given = consent::is_given(&files, &settings);
    // An --accept is compared in any case: whoever gives it relies on it.
    if !is_given || accepted.is_some() {
        consent::obtain(&files, &settings, accepted)?;
    }
    // The user asks for it, so a file that could not be prepared before gets another try.
    FailureMemory::new(&paths.plugin_failures())
        .forget(&sha256)
        .map_err(Failure::Record)?;
    store(&paths).update(|edit| {
        edit.consent_component(id, sha256, &manifest.permissions);
        edit.set_wanted(id, true);
        Ok(())
    })?;
    let start = running::start_of(&paths, id, &sha256);
    Ok(format!("{id} is on. {start}\n"))
}

/// Works whatever became of the plugin's files.
pub fn disable(id: &PluginId) -> Result<String, Failure> {
    let paths = Paths::from_env()?;
    let name = match find(&paths, id) {
        Ok(found) => found.name().to_owned(),
        Err(Failure::NoPlugin(..)) if !store(&paths).load()?.settings.is_wanted(id) => {
            return Err(Failure::NoPlugin(
                id.clone(),
                paths.plugins().display().to_string(),
            ));
        }
        Err(_) => id.to_string(),
    };
    store(&paths).update(|edit| {
        edit.set_wanted(id, false);
        Ok(())
    })?;
    Ok(format!("{name} is off\n"))
}

pub fn set(id: &PluginId, key: &SettingKey, text: &str) -> Result<String, Failure> {
    let paths = Paths::from_env()?;
    let found = find(&paths, id)?;
    let manifest = found.manifest();
    let spec = manifest.settings.get(key)?;
    let value = match spec.kind {
        SettingKind::Bool { .. } => text.parse().ok().map(SettingValue::Bool),
        SettingKind::Integer { .. } => text.parse().ok().map(SettingValue::Integer),
        SettingKind::Text { .. } | SettingKind::Choice { .. } => {
            Some(SettingValue::Text(text.to_owned()))
        }
    };
    let value = value.ok_or_else(|| spec.wrong_type())?;
    store(&paths).update(|edit| edit.set_value(manifest, key, value))?;
    let restart = if spec.needs_restart && running::is_there(&paths) {
        ". Restart Discord to use it"
    } else {
        ""
    };
    Ok(format!("{key} of {} is saved{restart}\n", found.name()))
}
