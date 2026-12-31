//! Changing settings, one choice at a time.

use std::collections::BTreeSet;
use std::ops::Deref;

use lyracord_api::{Manifest, Permission, PluginId, SettingError, SettingKey, SettingValue};

use super::document::Settings;
use super::json::Member;

/// What a change passed to [`SettingsStore::update`](super::SettingsStore::update) can do.
/// Everything [`Settings`] can tell is readable through it.
///
/// The settings behind it cannot be replaced as a whole. An older copy would undo what other
/// processes saved since, and would bring back permissions the user withdrew. So the only way
/// to a permission is [`grant`](Self::grant).
///
/// ```
/// # use lyracord_core::settings::{Settings, SettingsStore};
/// # fn demo(store: &SettingsStore, other: &SettingsStore, mut cached: Settings) {
/// store.update(|edit| { edit.set_active_theme(cached.active_theme().map(str::to_owned)); Ok(()) }).ok();
/// # }
/// ```
///
/// None of these compile:
///
/// ```compile_fail
/// # use lyracord_core::settings::{Settings, SettingsStore};
/// # fn demo(store: &SettingsStore, other: &SettingsStore, mut cached: Settings) {
/// store.update(|edit| { edit.clone_from(&cached); Ok(()) }).ok();
/// # }
/// ```
///
/// ```compile_fail
/// # use lyracord_core::settings::{Settings, SettingsStore};
/// # fn demo(store: &SettingsStore, other: &SettingsStore, mut cached: Settings) {
/// store.update(|edit| { *edit = cached; Ok(()) }).ok();
/// # }
/// ```
///
/// ```compile_fail
/// # use lyracord_core::settings::{Settings, SettingsStore};
/// # fn demo(store: &SettingsStore, other: &SettingsStore, mut cached: Settings) {
/// store.update(|edit| { **edit = cached; Ok(()) }).ok();
/// # }
/// ```
///
/// ```compile_fail
/// # use lyracord_core::settings::{Settings, SettingsStore};
/// # fn demo(store: &SettingsStore, other: &SettingsStore, mut cached: Settings) {
/// store.update(|edit| { std::mem::swap(edit, &mut cached); Ok(()) }).ok();
/// # }
/// ```
///
/// ```compile_fail
/// # use lyracord_core::settings::{Settings, SettingsStore};
/// # fn demo(store: &SettingsStore, other: &SettingsStore, mut cached: Settings) {
/// store.update(|edit| { std::mem::swap(&mut **edit, &mut cached); Ok(()) }).ok();
/// # }
/// ```
///
/// ```compile_fail
/// # use lyracord_core::settings::{Settings, SettingsStore};
/// # fn demo(store: &SettingsStore, other: &SettingsStore, mut cached: Settings) {
/// store.update(|a| { other.update(|b| { std::mem::swap(a, b); Ok(()) }).ok(); Ok(()) }).ok();
/// # }
/// ```
pub struct SettingsEdit<'a>(&'a mut Settings);

impl Deref for SettingsEdit<'_> {
    type Target = Settings;

    fn deref(&self) -> &Settings {
        self.0
    }
}

impl<'a> SettingsEdit<'a> {
    pub(super) fn new(settings: &'a mut Settings) -> Self {
        Self(settings)
    }

    /// `None` means Discord's own colors.
    pub fn set_active_theme(&mut self, theme: Option<String>) {
        self.0.active_theme = theme;
    }

    pub fn set_wanted(&mut self, plugin: &PluginId, wanted: bool) {
        self.0.entry_mut(plugin).enabled = wanted;
    }

    /// Records that the user agreed just now. Adds to what is already granted.
    pub fn grant(&mut self, plugin: &PluginId, permissions: &BTreeSet<Permission>) {
        let entry = self.0.entry_mut(plugin);
        // A grant by ID alone is not consent for a particular component file.
        entry.wasm_sha256 = None;
        entry
            .granted_permissions
            .extend(permissions.iter().map(|one| one.as_str().to_owned()));
    }

    /// Takes back every permission, also those only a newer version knows.
    pub fn revoke_permissions(&mut self, plugin: &PluginId) {
        let entry = self.0.entry_mut(plugin);
        entry.granted_permissions.clear();
        entry.wasm_sha256 = None;
    }

    /// Approve exactly this file and permission set, replacing any previous approval.
    pub fn consent_component(
        &mut self,
        plugin: &PluginId,
        hash: [u8; 32],
        permissions: &BTreeSet<Permission>,
    ) {
        self.revoke_permissions(plugin);
        self.grant(plugin, permissions);
        self.0.entry_mut(plugin).wasm_sha256 = Some(hash);
    }

    /// Stores one value. When the file repeats the setting, this one replaces them all.
    ///
    /// # Errors
    /// When the plugin has no such setting or the schema does not allow the value.
    pub fn set_value(
        &mut self,
        manifest: &Manifest,
        key: &SettingKey,
        value: SettingValue,
    ) -> Result<(), SettingError> {
        manifest.settings.check(key, &value)?;
        let member = match value {
            SettingValue::Bool(value) => Member::new(key.as_str(), value),
            SettingValue::Integer(value) => Member::new(key.as_str(), value),
            SettingValue::Text(value) => Member::new(key.as_str(), value),
        };
        let settings = &mut self.0.entry_mut(&manifest.id).settings;
        let is_same = |one: &Member| one.is_named(key.as_str());
        let index = settings.iter().position(is_same).unwrap_or(settings.len());
        settings.retain(|one| !is_same(one));
        settings.insert(index, member);
        Ok(())
    }
}
