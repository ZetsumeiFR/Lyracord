use std::convert::Infallible;

use thiserror::Error;

use crate::{
    Manifest, MessageSend, Permission, SettingError, SettingKey, SettingValue, Telemetry, Typing,
    UploadName, Verdict,
};

/// Why the host refused a call.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum HostError {
    #[error("the permission {0} is not granted")]
    PermissionDenied(Permission),
    #[error(transparent)]
    Setting(#[from] SettingError),
    #[error("over the limit: {0}")]
    LimitExceeded(String),
    #[error("not available: {0}")]
    Unavailable(String),
}

/// A plugin's own failure. The host turns the plugin off and shows the text to the user.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct PluginError(pub String);

impl From<HostError> for PluginError {
    fn from(error: HostError) -> Self {
        Self(error.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    Error,
    Warn,
    Info,
    Debug,
}

/// What a plugin can ask of Lyracord. Each plugin gets its own, so it sees only its own
/// settings and storage.
pub trait Host {
    /// The current value, or the default when the user chose none.
    ///
    /// # Errors
    /// When the manifest declares no such setting.
    fn setting(&self, key: &SettingKey) -> Result<SettingValue, HostError>;

    /// Writes a line to Lyracord's log. Lines over the host's limits are cut or dropped.
    fn log(&self, level: LogLevel, message: &str);

    /// # Errors
    /// Without [`Permission::Storage`], or when the storage cannot be read.
    fn storage_get(&self, key: &str) -> Result<Option<Vec<u8>>, HostError>;

    /// # Errors
    /// Without [`Permission::Storage`], over the size limit, or when nothing can be written.
    fn storage_set(&self, key: &str, value: &[u8]) -> Result<(), HostError>;

    /// # Errors
    /// Without [`Permission::Storage`], or when nothing can be written.
    fn storage_remove(&self, key: &str) -> Result<(), HostError>;
}

/// A plugin, built in or sandboxed. The host never makes two calls at once, but may make them
/// from different threads.
///
/// An error or a panic from any method turns the plugin off, and the event goes on with the
/// value it had before this plugin.
pub trait Plugin: Send {
    fn manifest(&self) -> &Manifest;

    /// Called before the first event, and again after each [`disable`](Self::disable).
    ///
    /// # Errors
    /// When the plugin cannot start.
    fn enable(&mut self, _host: &dyn Host) -> Result<(), PluginError> {
        Ok(())
    }

    /// # Errors
    /// When the plugin could not release something.
    fn disable(&mut self, _host: &dyn Host) -> Result<(), PluginError> {
        Ok(())
    }

    /// At least one setting changed; read the new values from the host.
    ///
    /// # Errors
    /// When the plugin cannot go on with the new values.
    fn settings_changed(&mut self, _host: &dyn Host) -> Result<(), PluginError> {
        Ok(())
    }

    /// # Errors
    /// When the plugin fails; see the trait.
    fn message_send(
        &mut self,
        _host: &dyn Host,
        _event: &MessageSend,
    ) -> Result<Verdict<String>, PluginError> {
        Ok(Verdict::Pass)
    }

    /// # Errors
    /// When the plugin fails; see the trait.
    fn upload_name(
        &mut self,
        _host: &dyn Host,
        _event: &UploadName,
    ) -> Result<Verdict<String>, PluginError> {
        Ok(Verdict::Pass)
    }

    /// # Errors
    /// When the plugin fails; see the trait.
    fn typing(
        &mut self,
        _host: &dyn Host,
        _event: &Typing,
    ) -> Result<Verdict<Infallible>, PluginError> {
        Ok(Verdict::Pass)
    }

    /// # Errors
    /// When the plugin fails; see the trait.
    fn telemetry(
        &mut self,
        _host: &dyn Host,
        _event: &Telemetry,
    ) -> Result<Verdict<Infallible>, PluginError> {
        Ok(Verdict::Pass)
    }
}
