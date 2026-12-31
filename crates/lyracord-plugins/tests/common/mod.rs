//! A host that holds settings and log lines in memory, and short ways to call a plugin.

#![allow(dead_code, reason = "each test file uses its own part of this module")]

use std::cell::RefCell;
use std::collections::BTreeMap;

use lyracord_api::{
    ChannelId, Host, HostError, LogLevel, MessageKind, MessageSend, Plugin, SettingKey,
    SettingValue, SettingsSchema, Telemetry, Typing, UploadName, Verdict,
};
use lyracord_plugins::jiff::{Timestamp, tz::TimeZone};
use lyracord_plugins::{AnonymiseFileNames, ClearUrls, Clock};
use proptest::test_runner::{Config, RngSeed};

#[derive(Default)]
pub struct FakeHost {
    values: RefCell<BTreeMap<SettingKey, SettingValue>>,
    logs: RefCell<Vec<(LogLevel, String)>>,
}

impl FakeHost {
    pub fn set(&self, plugin: &dyn Plugin, key: &str, value: &str) {
        let key: SettingKey = key.parse().unwrap();
        let value = SettingValue::Text(value.to_owned());
        plugin.manifest().settings.check(&key, &value).unwrap();
        self.values.borrow_mut().insert(key, value);
    }

    /// The lines written so far, and none after.
    pub fn take_logs(&self) -> Vec<(LogLevel, String)> {
        self.logs.take()
    }
}

/// The host of one plugin: a value set by the test, else the default of the manifest.
pub struct PluginHost<'a> {
    values: &'a FakeHost,
    settings: SettingsSchema,
}

impl<'a> PluginHost<'a> {
    pub fn new(values: &'a FakeHost, plugin: &dyn Plugin) -> Self {
        let settings = plugin.manifest().settings.clone();
        Self { values, settings }
    }

    /// A host that knows no setting, so that every read fails.
    pub fn without_settings(values: &'a FakeHost) -> Self {
        Self {
            values,
            settings: SettingsSchema::default(),
        }
    }
}

impl Host for PluginHost<'_> {
    fn setting(&self, key: &SettingKey) -> Result<SettingValue, HostError> {
        let default = self.settings.get(key)?.default_value();
        Ok(self
            .values
            .values
            .borrow()
            .get(key)
            .cloned()
            .unwrap_or(default))
    }

    fn log(&self, level: LogLevel, message: &str) {
        self.values
            .logs
            .borrow_mut()
            .push((level, message.to_owned()));
    }

    fn storage_get(&self, _key: &str) -> Result<Option<Vec<u8>>, HostError> {
        Err(HostError::Unavailable("storage".to_owned()))
    }

    fn storage_set(&self, _key: &str, _value: &[u8]) -> Result<(), HostError> {
        Err(HostError::Unavailable("storage".to_owned()))
    }

    fn storage_remove(&self, _key: &str) -> Result<(), HostError> {
        Err(HostError::Unavailable("storage".to_owned()))
    }
}

/// Exactly one warning was written; it names `setting` and does not quote `content`, when that
/// is long enough to be told from the sentence around it.
#[track_caller]
pub fn assert_one_warning(values: &FakeHost, setting: &str, content: &str) {
    let logs = values.take_logs();
    assert_eq!(logs.len(), 1, "{logs:?}");
    let (level, line) = &logs[0];
    assert_eq!(*level, LogLevel::Warn, "{line}");
    assert!(line.contains(setting), "{line}");
    if content.trim().chars().count() >= 2 {
        assert!(!line.contains(content), "{line}");
    }
}

/// The text that goes on after the plugin saw a message.
pub fn send(plugin: &mut dyn Plugin, kind: MessageKind, text: &str) -> String {
    let values = FakeHost::default();
    let host = PluginHost::new(&values, plugin);
    let event = MessageSend {
        channel: ChannelId(1),
        kind,
        text: text.to_owned(),
    };
    match plugin.message_send(&host, &event).unwrap() {
        Verdict::Pass => event.text,
        Verdict::Replace(new) => {
            assert_ne!(new, event.text, "a replacement that changes nothing");
            new
        }
        Verdict::Block => panic!("the message was blocked"),
    }
}

pub fn upload(plugin: &mut dyn Plugin, values: &FakeHost, name: &str) -> String {
    let host = PluginHost::new(values, plugin);
    let event = UploadName {
        name: name.to_owned(),
    };
    match plugin.upload_name(&host, &event).unwrap() {
        Verdict::Pass => event.name,
        Verdict::Replace(new) => new,
        Verdict::Block => panic!("the upload was blocked"),
    }
}

pub fn typing_blocked(plugin: &mut dyn Plugin, channel: u64) -> bool {
    let values = FakeHost::default();
    let host = PluginHost::new(&values, plugin);
    let event = Typing {
        channel: ChannelId(channel),
    };
    match plugin.typing(&host, &event).unwrap() {
        Verdict::Pass => false,
        Verdict::Block => true,
        Verdict::Replace(never) => match never {},
    }
}

pub fn report_blocked(plugin: &mut dyn Plugin, report: Telemetry) -> bool {
    let values = FakeHost::default();
    let host = PluginHost::new(&values, plugin);
    match plugin.telemetry(&host, &report).unwrap() {
        Verdict::Pass => false,
        Verdict::Block => true,
        Verdict::Replace(never) => match never {},
    }
}

/// The message after ClearURLs saw it as a new message.
pub fn clean(text: &str) -> String {
    send(&mut ClearUrls::new(), MessageKind::New, text)
}

/// Each input becomes the paired output.
#[track_caller]
pub fn assert_cleans(table: &[(&str, &str)]) {
    for (input, expected) in table {
        assert_eq!(clean(input), *expected, "input: {input:?}");
    }
}

/// Each input stays byte for byte.
#[track_caller]
pub fn assert_unchanged(table: &[&str]) {
    for input in table {
        assert_eq!(clean(input), *input, "input: {input:?}");
    }
}

/// Draws 0, then 1, and so on.
pub fn naming_plugin() -> AnonymiseFileNames {
    let mut next = 0;
    let random = Box::new(move || {
        next += 1;
        next - 1
    });
    AnonymiseFileNames::new(clock("2026-12-31T11:00:00Z", "Europe/Paris"), random)
}

/// The new name from a plugin whose next draw is 0.
pub fn rename(values: &FakeHost, name: &str) -> String {
    let mut plugin = naming_plugin();
    let host = PluginHost::new(values, &plugin);
    plugin.enable(&host).unwrap();
    upload(&mut plugin, values, name)
}

pub fn with_style(style: &str) -> FakeHost {
    let values = FakeHost::default();
    values.set(&naming_plugin(), "style", style);
    values
}

/// A clock that stands still at an instant such as `2026-12-31T11:00:00Z`, in the given zone.
pub fn clock(instant: &str, zone: &str) -> Clock {
    let instant: Timestamp = instant.parse().unwrap();
    let now = instant.to_zoned_datetime(TimeZone::get(zone).unwrap());
    Box::new(move || now.clone())
}

/// Property tests draw the same cases on every run.
pub fn repeatable() -> Config {
    Config {
        rng_seed: RngSeed::Fixed(0x006c_7972_6163_6f72),
        failure_persistence: None,
        ..Config::default()
    }
}
