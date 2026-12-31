//! The contract between Lyracord and its plugins.
//!
//! Data and two traits, nothing else: no pointer, no interface type of Discord, no input or
//! output. Within version 1 the contract only grows.

mod event;
mod id;
mod manifest;
mod permission;
mod plugin;
mod setting;
mod site;

pub use event::{ChannelId, MessageKind, MessageSend, Telemetry, Typing, UploadName, Verdict};
pub use id::{InvalidId, PluginId, SettingKey};
pub use manifest::Manifest;
pub use permission::{Permission, UnknownPermission};
pub use plugin::{Host, HostError, LogLevel, Plugin, PluginError};
pub use setting::{
    ChoiceOption, SchemaError, SettingError, SettingKind, SettingSpec, SettingValue, SettingsSchema,
};
pub use site::{SiteId, UnknownSite};
