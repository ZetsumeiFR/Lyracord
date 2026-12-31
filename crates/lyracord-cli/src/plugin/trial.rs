//! One life of a plugin with made-up events, in the engine and the sandbox of the client.

use std::fmt::Debug;
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, anyhow};
use lyracord_api::{
    ChannelId, HostError, LogLevel, Manifest, MessageKind, MessageSend, Permission, PluginId,
    SettingKey, SettingKind, SettingValue, SiteId, Typing, UploadName,
};
use lyracord_core::engine::{Engine, Event, Outcome, PluginState, Services};
use lyracord_core::settings::{SettingsEdit, SettingsStore};
use lyracord_wasm::{ComponentPlugin, PluginServices};

use super::printable;

pub struct Trial {
    /// What became of each event.
    pub events: Vec<String>,
    pub log: Vec<String>,
    /// Why the plugin ended up off, when it did.
    pub fault: Option<String>,
}

struct Run<'a> {
    manifest: &'a Manifest,
    engine: Engine,
    store: SettingsStore,
    log: Log,
    trial: Trial,
}

type Log = Arc<Mutex<Vec<String>>>;

/// The client's services, except that no line is lost because of the clock.
struct Listener {
    services: PluginServices,
    log: Log,
}

impl Services for Listener {
    fn log(&self, _: &PluginId, _: LogLevel, message: &str) {
        /// Enough to read, and an end to a plugin that logs in a loop.
        const MAX_LINES: usize = 200;
        let mut lines = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        if lines.len() < MAX_LINES {
            // The client cuts a line at the same place.
            lines.push(message.chars().take(200).collect());
        }
    }
    fn storage_get(&self, id: &PluginId, key: &str) -> Result<Option<Vec<u8>>, HostError> {
        self.services.storage_get(id, key)
    }
    fn storage_set(&self, id: &PluginId, key: &str, value: &[u8]) -> Result<(), HostError> {
        self.services.storage_set(id, key, value)
    }
    fn storage_remove(&self, id: &PluginId, key: &str) -> Result<(), HostError> {
        self.services.storage_remove(id, key)
    }
}

/// Goes on until the plugin fails or everything was tried. An error is one of this computer,
/// not of the plugin.
pub fn run(candidate: &ComponentPlugin) -> Result<Trial> {
    let manifest = candidate.manifest();
    let folder = tempfile::tempdir().context("cannot create a temporary folder")?;
    let services = PluginServices::open(&folder.path().join("storage"), [&manifest.id])
        .context("cannot prepare the plugin's storage")?;
    // The events are made up, so the author may see everything the plugin says.
    let log = Log::default();
    let engine = Engine::revealing_private_text(Listener {
        services,
        log: log.clone(),
    });
    engine.set_ready_sites(SiteId::ALL.into());
    let mut run = Run {
        manifest,
        engine,
        store: SettingsStore::new(folder.path().join("settings")),
        log,
        trial: Trial {
            events: Vec::new(),
            log: Vec::new(),
            fault: None,
        },
    };
    run.change(|edit| {
        edit.consent_component(&manifest.id, candidate.sha256(), &manifest.permissions);
        edit.set_wanted(&manifest.id, true);
    })?;
    candidate
        .register(&run.engine)
        .context("cannot start a thread")?
        .join()
        .map_err(|_| anyhow!("the sandbox crashed"))??;
    run.live()?;
    let mut trial = run.trial;
    trial.log = std::mem::take(&mut *run.log.lock().unwrap_or_else(PoisonError::into_inner));
    Ok(trial)
}

impl Run<'_> {
    fn live(&mut self) -> Result<()> {
        if !self.is_well() || !self.events() {
            return Ok(());
        }
        // Every setting gets another allowed value, and the events come again.
        for others in other_values(self.manifest) {
            let manifest = self.manifest;
            let named: Vec<_> = others
                .iter()
                .map(|(key, value)| match value {
                    SettingValue::Bool(value) => format!("{key} = {value}"),
                    SettingValue::Integer(value) => format!("{key} = {value}"),
                    SettingValue::Text(value) => format!("{key} = {}", quoted(value.as_str())),
                })
                .collect();
            self.trial
                .events
                .push(format!("with {}:", named.join(", ")));
            self.store
                .update(|edit| {
                    for (key, value) in others {
                        edit.set_value(manifest, &key, value)?;
                    }
                    Ok(())
                })
                .context("cannot save the settings of the trial")?;
            self.apply()?;
            if !self.is_well() || !self.events() {
                return Ok(());
            }
        }
        // Off, and on again.
        for wanted in [false, true, false] {
            let id = &self.manifest.id;
            self.change(|edit| edit.set_wanted(id, wanted))?;
            if !self.is_well() {
                break;
            }
        }
        Ok(())
    }

    fn change(&self, change: impl FnOnce(&mut SettingsEdit<'_>)) -> Result<()> {
        self.store
            .update(|edit| {
                change(edit);
                Ok(())
            })
            .context("cannot save the settings of the trial")?;
        self.apply()
    }

    fn apply(&self) -> Result<()> {
        self.engine
            .update_settings(|| self.store.load().map(|loaded| loaded.settings))
            .context("cannot apply the settings of the trial")
    }

    fn is_well(&mut self) -> bool {
        self.trial.fault = match self.engine.plugins().pop().map(|one| one.state) {
            Some(PluginState::Faulted { reason } | PluginState::Unavailable { reason }) => {
                Some(reason)
            }
            Some(PluginState::Enabled | PluginState::Disabled) => None,
            Some(PluginState::Enabling | PluginState::Disabling) | None => {
                Some("did not finish starting or stopping".to_owned())
            }
        };
        self.trial.fault.is_none()
    }

    fn events(&mut self) -> bool {
        let long = "Ünïcödé 🦀 https://example.org/?a=1 ".repeat(120);
        let long: String = long.chars().take(4000).collect();
        let texts = ["Hello from lyracord plugin check", "", &long];
        for (kind, permission) in [
            (MessageKind::New, Permission::MessageSend),
            (MessageKind::Edit, Permission::MessageEdit),
        ] {
            for text in texts {
                let event = MessageSend {
                    channel: ChannelId(1),
                    kind,
                    text: text.to_owned(),
                };
                if !self.deliver(permission, text, event, |event| event.text) {
                    return false;
                }
            }
        }
        for name in ["photo.png", "Ünïcödé 🦀"] {
            let event = UploadName {
                name: name.to_owned(),
            };
            if !self.deliver(Permission::UploadName, name, event, |event| event.name) {
                return false;
            }
        }
        let event = Typing {
            channel: ChannelId(1),
        };
        self.deliver(Permission::Typing, "", event, |_| String::new())
    }

    /// Whether the plugin still runs. Without the permission it does not get the event.
    fn deliver<E: Event + Debug>(
        &mut self,
        permission: Permission,
        given: &str,
        event: E,
        text: impl FnOnce(E) -> String,
    ) -> bool {
        if !self.manifest.permissions.contains(&permission) {
            return true;
        }
        let answer = match self.engine.deliver(event) {
            Outcome::Blocked => "blocked".to_owned(),
            Outcome::Continue(event) => match text(event) {
                same if same == given => "passed".to_owned(),
                other => format!("became {}", quoted(&other)),
            },
        };
        let well = self.is_well();
        let answer = if well { answer } else { "failed".to_owned() };
        let given = if permission == Permission::Typing {
            String::new()
        } else {
            quoted(given) + " "
        };
        self.trial
            .events
            .push(format!("{permission}: {given}{answer}"));
        well
    }
}

fn quoted(text: &str) -> String {
    const SHOWN: usize = 60;
    let mut short: String = printable(text).chars().take(SHOWN).collect();
    if text.chars().count() > SHOWN {
        short += "...";
    }
    format!("\"{short}\"")
}

/// Rounds of values for all settings that allow more than their default. A number gets both ends
/// of its range, one round each.
fn other_values(manifest: &Manifest) -> Vec<Vec<(SettingKey, SettingValue)>> {
    let others: Vec<_> = manifest
        .settings
        .specs()
        .iter()
        .map(|spec| (&spec.key, others(&spec.kind)))
        .filter(|(_, values)| !values.is_empty())
        .collect();
    let rounds = others.iter().map(|(_, values)| values.len()).max();
    (0..rounds.unwrap_or(0))
        .map(|round| {
            let value = |values: &[SettingValue]| values[round.min(values.len() - 1)].clone();
            others
                .iter()
                .map(|(key, values)| ((*key).clone(), value(values)))
                .collect()
        })
        .collect()
}

fn others(kind: &SettingKind) -> Vec<SettingValue> {
    match kind {
        SettingKind::Bool { default } => vec![SettingValue::Bool(!default)],
        SettingKind::Integer { default, min, max } => [min, max]
            .into_iter()
            .filter(|one| *one != default)
            .map(|one| SettingValue::Integer(*one))
            .collect(),
        SettingKind::Text { default } if default.is_empty() => {
            vec![SettingValue::Text("Ünïcödé 🦀".to_owned())]
        }
        SettingKind::Text { .. } => vec![SettingValue::Text(String::new())],
        SettingKind::Choice { default, options } => options
            .iter()
            .find(|one| one.value != *default)
            .map(|one| SettingValue::Text(one.value.clone()))
            .into_iter()
            .collect(),
    }
}
