//! The built-in plugins. All of them are off until the user turns them on.
//!
//! A plugin reads no clock and no random source itself: the host passes them in.

mod anonymise_file_names;
mod clear_urls;
mod id;
mod markdown;
mod no_track;
mod send_timestamps;
mod silent_typing;

use std::collections::BTreeSet;

pub use anonymise_file_names::AnonymiseFileNames;
pub use clear_urls::ClearUrls;
pub use id::is_built_in;
pub use jiff;
pub use no_track::NoTrack;
pub use send_timestamps::SendTimestamps;
pub use silent_typing::SilentTyping;

use lyracord_api::{
    Host, LogLevel, Manifest, Permission, Plugin, SettingKey, SettingKind, SettingSpec,
    SettingValue, SettingsSchema, SiteId,
};

use id::BuiltIn;

/// The current time in the user's time zone, such as `Box::new(jiff::ZonedDateTime::now)`.
pub type Clock = Box<dyn Fn() -> jiff::ZonedDateTime + Send>;

/// Draws 64 random bits.
pub type Random = Box<dyn FnMut() -> u64 + Send>;

/// Every built-in plugin, new and without anything turned on. `clock` and `random` give each plugin
/// that needs one its own.
pub fn all(clock: impl Fn() -> Clock, random: impl Fn() -> Random) -> Vec<Box<dyn Plugin>> {
    vec![
        Box::new(AnonymiseFileNames::new(clock(), random())),
        Box::new(ClearUrls::new()),
        Box::new(NoTrack::new()),
        Box::new(SendTimestamps::new(clock())),
        Box::new(SilentTyping::new()),
    ]
}

#[expect(clippy::expect_used, reason = "the texts are constants of this crate")]
fn manifest(
    id: BuiltIn,
    name: &str,
    description: &str,
    site: SiteId,
    permissions: &[Permission],
    settings: Vec<SettingSpec>,
) -> Manifest {
    Manifest {
        id: id.as_str().parse().expect("a built-in plugin id is valid"),
        name: name.to_owned(),
        description: description.to_owned(),
        version: env!("CARGO_PKG_VERSION")
            .parse()
            .expect("Cargo only builds valid versions"),
        authors: vec!["Lyracord".to_owned()],
        required_sites: BTreeSet::from([site]),
        optional_sites: BTreeSet::new(),
        permissions: permissions.iter().copied().collect(),
        settings: SettingsSchema::new(settings).expect("a built-in schema is consistent"),
    }
}

#[expect(clippy::expect_used, reason = "the keys are constants of this crate")]
fn setting_key(key: &str) -> SettingKey {
    key.parse().expect("a built-in setting key is valid")
}

fn setting(key: &str, label: &str, description: &str, kind: SettingKind) -> SettingSpec {
    SettingSpec {
        key: setting_key(key),
        label: label.to_owned(),
        description: description.to_owned(),
        kind,
        needs_restart: false,
    }
}

/// The text of a setting, or `None` when the host cannot give one.
fn text_setting(host: &dyn Host, key: &str) -> Option<String> {
    match host.setting(&setting_key(key)) {
        Ok(SettingValue::Text(text)) => Some(text),
        Ok(SettingValue::Bool(_) | SettingValue::Integer(_)) | Err(_) => None,
    }
}

/// Tells the user that a setting cannot be used and what the plugin does instead. The value
/// stays out of the log: it may be private.
fn warn(host: &dyn Host, plugin: &str, label: &str, instead: &str) {
    host.log(
        LogLevel::Warn,
        &format!("{plugin}: the setting \"{label}\" cannot be used, so {instead}."),
    );
}
