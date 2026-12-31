use std::convert::Infallible;

use lyracord_api::Telemetry;

use super::deadline::{Point, reach};
use super::*;

/// Writes down that it was given an event and what its storage says, and answers.
pub(super) struct Witness {
    pub(super) manifest: Manifest,
    pub(super) journal: Journal,
    /// Otherwise it lets everything pass, and leaves its storage alone.
    pub(super) blocks: bool,
}

impl Witness {
    fn note(&self, host: &dyn Host) {
        let id = &self.manifest.id;
        self.journal.add(format!("{id} was asked"));
        if self.blocks {
            reach(Point::InPlugin);
            let storage = match host.storage_get("key") {
                Ok(_) => "open",
                Err(HostError::PermissionDenied(_)) => "denied",
                Err(_) => "broken",
            };
            self.journal.add(format!("{id} storage {storage}"));
        }
    }

    fn answer<T>(&self, host: &dyn Host) -> Result<Verdict<T>, PluginError> {
        self.note(host);
        Ok(if self.blocks {
            Verdict::Block
        } else {
            Verdict::Pass
        })
    }
}

impl Plugin for Witness {
    fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn message_send(
        &mut self,
        host: &dyn Host,
        _event: &MessageSend,
    ) -> Result<Verdict<String>, PluginError> {
        self.answer(host)
    }

    fn upload_name(
        &mut self,
        host: &dyn Host,
        _event: &UploadName,
    ) -> Result<Verdict<String>, PluginError> {
        self.answer(host)
    }

    fn typing(
        &mut self,
        host: &dyn Host,
        _event: &Typing,
    ) -> Result<Verdict<Infallible>, PluginError> {
        self.answer(host)
    }

    fn telemetry(
        &mut self,
        host: &dyn Host,
        _event: &Telemetry,
    ) -> Result<Verdict<Infallible>, PluginError> {
        self.answer(host)
    }
}
