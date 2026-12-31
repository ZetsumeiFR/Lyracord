//! What a plugin can ask for during a call. Every request looks up the grants of that moment.

use lyracord_api::{Host, HostError, LogLevel, Permission, SettingKey, SettingValue};

use super::shared::{Shared, lock};
use super::slot::Slot;

/// What the host logs instead of a text that could repeat private data.
const WITHHELD: &str = "(text withheld, this plugin has seen private data)";

/// What one plugin sees of Lyracord during a call.
pub(super) struct PluginHost<'call> {
    pub(super) slot: &'call Slot,
    pub(super) shared: &'call Shared,
}

impl PluginHost<'_> {
    fn check(&self, permission: Permission) -> Result<(), HostError> {
        if lock(&self.shared.world).allows(self.slot, permission) {
            Ok(())
        } else {
            Err(HostError::PermissionDenied(permission))
        }
    }
}

impl Host for PluginHost<'_> {
    fn setting(&self, key: &SettingKey) -> Result<SettingValue, HostError> {
        self.slot.expect_private_data();
        let world = lock(&self.shared.world);
        if !world.consented(self.slot) {
            return Err(HostError::Unavailable("component consent withdrawn".into()));
        }
        Ok(world.settings.value(&self.slot.manifest, key)?)
    }

    fn log(&self, level: LogLevel, message: &str) {
        if !lock(&self.shared.world).consented(self.slot) {
            return;
        }
        let message = if self.slot.may_speak(self.shared) {
            message
        } else {
            WITHHELD
        };
        self.shared
            .services
            .log(&self.slot.manifest.id, level, message);
    }

    fn storage_get(&self, key: &str) -> Result<Option<Vec<u8>>, HostError> {
        self.check(Permission::Storage)?;
        self.slot.expect_private_data();
        let value = self
            .shared
            .services
            .storage_get(&self.slot.manifest.id, key)?;
        // Reading may have taken long enough for the permission to go away.
        self.check(Permission::Storage)?;
        Ok(value)
    }

    fn storage_set(&self, key: &str, value: &[u8]) -> Result<(), HostError> {
        self.check(Permission::Storage)?;
        self.slot.expect_private_data();
        self.shared
            .services
            .storage_set(&self.slot.manifest.id, key, value)
    }

    fn storage_remove(&self, key: &str) -> Result<(), HostError> {
        self.check(Permission::Storage)?;
        self.slot.expect_private_data();
        self.shared
            .services
            .storage_remove(&self.slot.manifest.id, key)
    }
}
