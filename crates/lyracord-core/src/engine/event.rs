//! What the engine has to know about each event of the contract.

use std::convert::Infallible;

use lyracord_api::{
    Host, MessageSend, Permission, Plugin, PluginError, SiteId, Telemetry, Typing, UploadName,
    Verdict,
};

/// The longest file name Linux and macOS allow, in bytes.
const MAX_NAME: usize = 255;

/// An event the engine can take through the plugins.
pub trait Event: Offer {}

impl<E: Offer> Event for E {}

/// Out of reach for other modules, so that only the events of the contract are events.
pub trait Offer: Clone + Send + 'static {
    /// What a plugin may put in place.
    type Value;

    const SITE: SiteId;

    /// Completes "crashed while ...".
    const ACTIVITY: &'static str;

    fn needed_permission(&self) -> Permission;

    fn offer(
        &self,
        plugin: &mut dyn Plugin,
        host: &dyn Host,
    ) -> Result<Verdict<Self::Value>, PluginError>;

    /// The event with the plugin's value, or `None` when Discord could not use that value.
    fn replaced(self, value: Self::Value) -> Option<Self>;
}

impl Offer for MessageSend {
    type Value = String;

    const SITE: SiteId = Self::SITE;
    const ACTIVITY: &'static str = "handling a message";

    fn needed_permission(&self) -> Permission {
        self.permission()
    }

    fn offer(
        &self,
        plugin: &mut dyn Plugin,
        host: &dyn Host,
    ) -> Result<Verdict<String>, PluginError> {
        plugin.message_send(host, self)
    }

    /// A plugin that wants no message sent has to block it. Emptying it would be an accident:
    /// a new message could not be sent, and an edit would ask to delete the message.
    fn replaced(self, text: String) -> Option<Self> {
        let emptied = text.trim().is_empty() && !self.text.trim().is_empty();
        (!emptied).then_some(Self { text, ..self })
    }
}

impl Offer for UploadName {
    type Value = String;

    const SITE: SiteId = Self::SITE;
    const ACTIVITY: &'static str = "handling an upload";

    fn needed_permission(&self) -> Permission {
        Self::PERMISSION
    }

    fn offer(
        &self,
        plugin: &mut dyn Plugin,
        host: &dyn Host,
    ) -> Result<Verdict<String>, PluginError> {
        plugin.upload_name(host, self)
    }

    fn replaced(self, name: String) -> Option<Self> {
        let is_file_name = !name.trim().is_empty()
            && name.len() <= MAX_NAME
            && name != "."
            && name != ".."
            && !name.contains(|one: char| one == '/' || one == '\\' || one.is_control());
        is_file_name.then_some(Self { name })
    }
}

impl Offer for Typing {
    type Value = Infallible;

    const SITE: SiteId = Self::SITE;
    const ACTIVITY: &'static str = "handling a typing notice";

    fn needed_permission(&self) -> Permission {
        Self::PERMISSION
    }

    fn offer(
        &self,
        plugin: &mut dyn Plugin,
        host: &dyn Host,
    ) -> Result<Verdict<Infallible>, PluginError> {
        plugin.typing(host, self)
    }

    fn replaced(self, value: Infallible) -> Option<Self> {
        match value {}
    }
}

impl Offer for Telemetry {
    type Value = Infallible;

    const SITE: SiteId = Self::SITE;
    const ACTIVITY: &'static str = "handling a report";

    fn needed_permission(&self) -> Permission {
        Self::PERMISSION
    }

    fn offer(
        &self,
        plugin: &mut dyn Plugin,
        host: &dyn Host,
    ) -> Result<Verdict<Infallible>, PluginError> {
        plugin.telemetry(host, self)
    }

    fn replaced(self, value: Infallible) -> Option<Self> {
        match value {}
    }
}
