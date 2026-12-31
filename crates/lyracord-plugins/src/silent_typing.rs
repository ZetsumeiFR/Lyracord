use std::collections::BTreeSet;
use std::convert::Infallible;

use lyracord_api::{
    ChannelId, Host, Manifest, Permission, Plugin, PluginError, SettingKind, SiteId, Typing,
    Verdict,
};

const NAME: &str = "SilentTyping";
const EXCEPTIONS: &str = "except-channels";
const EXCEPTIONS_LABEL: &str = "Channels that still see you typing";

/// Stops the typing notice, except in the channels the user lists.
pub struct SilentTyping {
    manifest: Manifest,
    exceptions: BTreeSet<ChannelId>,
}

impl SilentTyping {
    #[must_use]
    pub fn new() -> Self {
        let exceptions = crate::setting(
            EXCEPTIONS,
            EXCEPTIONS_LABEL,
            "Channel IDs, separated by commas or spaces.",
            SettingKind::Text {
                default: String::new(),
            },
        );
        let manifest = crate::manifest(
            crate::id::BuiltIn::SilentTyping,
            NAME,
            "Hides from others that you are typing.",
            SiteId::Typing,
            &[Permission::Typing],
            vec![exceptions],
        );
        Self {
            manifest,
            exceptions: BTreeSet::new(),
        }
    }

    /// Takes the whole list. When any part of it is wrong, no channel is an exception, so that a
    /// typo never shows the user typing.
    fn load(&mut self, host: &dyn Host) {
        match crate::text_setting(host, EXCEPTIONS)
            .as_deref()
            .and_then(channels)
        {
            Some(channels) => self.exceptions = channels,
            None => {
                self.exceptions.clear();
                crate::warn(
                    host,
                    NAME,
                    EXCEPTIONS_LABEL,
                    "typing stays hidden in every channel until it lists channel IDs",
                );
            }
        }
    }
}

fn channels(list: &str) -> Option<BTreeSet<ChannelId>> {
    list.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|word| !word.is_empty())
        .map(channel)
        .collect()
}

fn channel(word: &str) -> Option<ChannelId> {
    word.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| word.parse().ok())
        .flatten()
        .filter(|&id| id > 0)
        .map(ChannelId)
}

impl Default for SilentTyping {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for SilentTyping {
    fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn enable(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        self.load(host);
        Ok(())
    }

    fn settings_changed(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        self.load(host);
        Ok(())
    }

    fn typing(
        &mut self,
        _host: &dyn Host,
        event: &Typing,
    ) -> Result<Verdict<Infallible>, PluginError> {
        Ok(if self.exceptions.contains(&event.channel) {
            Verdict::Pass
        } else {
            Verdict::Block
        })
    }
}
