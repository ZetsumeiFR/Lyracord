use std::collections::BTreeSet;

use lyracord_api::{SettingKind, SettingSpec, SettingsSchema};

use super::*;

type Hook = Box<dyn FnMut(&dyn Host) -> Result<(), PluginError> + Send>;
type OnMessage =
    Box<dyn FnMut(&dyn Host, &MessageSend) -> Result<Verdict<String>, PluginError> + Send>;

/// A plugin whose every method is given by the test.
pub(super) struct Probe {
    pub(super) manifest: Manifest,
    enable: Hook,
    disable: Hook,
    settings_changed: Hook,
    message: OnMessage,
}

impl Probe {
    /// Wants messages and edits, needs their site and passes everything.
    pub(super) fn new(id: &str) -> Self {
        Self {
            manifest: Manifest {
                id: plugin_id(id),
                name: id.to_owned(),
                description: String::new(),
                version: semver::Version::new(1, 0, 0),
                authors: Vec::new(),
                required_sites: [SiteId::MessageSend].into(),
                optional_sites: BTreeSet::new(),
                permissions: [Permission::MessageSend, Permission::MessageEdit].into(),
                settings: SettingsSchema::new(vec![SettingSpec {
                    key: speed(),
                    label: "Speed".to_owned(),
                    description: String::new(),
                    kind: SettingKind::Integer {
                        default: 3,
                        min: 0,
                        max: 9,
                    },
                    needs_restart: false,
                }])
                .expect("a valid schema"),
            },
            enable: Box::new(|_| Ok(())),
            disable: Box::new(|_| Ok(())),
            settings_changed: Box::new(|_| Ok(())),
            message: Box::new(|_, _| Ok(Verdict::Pass)),
        }
    }

    /// Adds its id to the end of every message.
    pub(super) fn appending(id: &str) -> Self {
        let suffix = format!(" {id}");
        Self::new(id).on_message(move |_, event| Ok(Verdict::Replace(event.text.clone() + &suffix)))
    }

    pub(super) fn on_message(
        mut self,
        message: impl FnMut(&dyn Host, &MessageSend) -> Result<Verdict<String>, PluginError>
        + Send
        + 'static,
    ) -> Self {
        self.message = Box::new(message);
        self
    }

    pub(super) fn on_enable(
        mut self,
        hook: impl FnMut(&dyn Host) -> Result<(), PluginError> + Send + 'static,
    ) -> Self {
        self.enable = Box::new(hook);
        self
    }

    pub(super) fn on_disable(
        mut self,
        hook: impl FnMut(&dyn Host) -> Result<(), PluginError> + Send + 'static,
    ) -> Self {
        self.disable = Box::new(hook);
        self
    }

    pub(super) fn on_settings(
        mut self,
        hook: impl FnMut(&dyn Host) -> Result<(), PluginError> + Send + 'static,
    ) -> Self {
        self.settings_changed = Box::new(hook);
        self
    }

    pub(super) fn with(mut self, change: impl FnOnce(&mut Manifest)) -> Self {
        change(&mut self.manifest);
        self
    }

    /// Writes its starts and stops into the journal.
    pub(super) fn journaled(self, journal: &Journal) -> Self {
        let id = self.manifest.id.clone();
        let (starts, stops) = (journal.clone(), journal.clone());
        let line = format!("{id} on");
        let end = format!("{id} off");
        self.on_enable(move |_| {
            starts.add(line.clone());
            Ok(())
        })
        .on_disable(move |_| {
            stops.add(end.clone());
            Ok(())
        })
    }
}

impl Plugin for Probe {
    fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn enable(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        (self.enable)(host)
    }

    fn disable(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        (self.disable)(host)
    }

    fn settings_changed(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        (self.settings_changed)(host)
    }

    fn message_send(
        &mut self,
        host: &dyn Host,
        event: &MessageSend,
    ) -> Result<Verdict<String>, PluginError> {
        (self.message)(host, event)
    }

    fn upload_name(
        &mut self,
        host: &dyn Host,
        event: &UploadName,
    ) -> Result<Verdict<String>, PluginError> {
        host.log(LogLevel::Info, &event.name);
        // The name is the answer the test wants.
        Ok(Verdict::Replace(event.name.replace("ask:", "")))
    }

    fn typing(
        &mut self,
        _host: &dyn Host,
        _event: &Typing,
    ) -> Result<Verdict<std::convert::Infallible>, PluginError> {
        Ok(Verdict::Block)
    }
}
