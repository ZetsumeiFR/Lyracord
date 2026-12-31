mod common;

use common::{FakeHost, PluginHost, assert_one_warning, repeatable, typing_blocked};
use lyracord_api::{Permission, Plugin, SiteId};
use lyracord_plugins::SilentTyping;
use proptest::prelude::*;

const SETTING: &str = "Channels that still see you typing";

/// A plugin enabled with this list, and the host that holds its log.
fn with_list(list: &str) -> (SilentTyping, FakeHost) {
    let values = FakeHost::default();
    let mut plugin = SilentTyping::new();
    values.set(&plugin, "except-channels", list);
    let host = PluginHost::new(&values, &plugin);
    plugin.enable(&host).unwrap();
    (plugin, values)
}

#[track_caller]
fn assert_blocked_everywhere(plugin: &mut SilentTyping) {
    for channel in [1, 12, 34, 56, 99, u64::MAX] {
        assert!(typing_blocked(plugin, channel), "channel {channel}");
    }
}

#[test]
fn blocks_every_channel_by_default() {
    let (mut plugin, values) = with_list("");
    assert_blocked_everywhere(&mut plugin);
    assert_eq!(values.take_logs(), []);
}

#[test]
fn lets_listed_channels_through() {
    for list in ["12,34", "12 34", " 12 ,\n34, ", "34,,12,12"] {
        let (mut plugin, values) = with_list(list);
        assert!(!typing_blocked(&mut plugin, 12), "{list:?}");
        assert!(!typing_blocked(&mut plugin, 34), "{list:?}");
        assert!(typing_blocked(&mut plugin, 1), "{list:?}");
        assert_eq!(values.take_logs(), [], "{list:?}");
    }
}

#[test]
fn a_malformed_list_stays_on_and_blocks_everywhere() {
    for list in [
        "general",
        "12,abc",
        "<#12>",
        "12;34",
        "-5",
        "+5",
        "0",
        "１２",
        "18446744073709551616",
    ] {
        let (mut plugin, values) = with_list(list);
        assert_blocked_everywhere(&mut plugin);
        assert_one_warning(&values, SETTING, list);
    }
}

#[test]
fn a_bad_change_drops_every_exception() {
    let values = FakeHost::default();
    let mut plugin = SilentTyping::new();
    values.set(&plugin, "except-channels", "12,34");
    let host = PluginHost::new(&values, &plugin);
    plugin.enable(&host).unwrap();
    values.set(&plugin, "except-channels", "34");
    plugin.settings_changed(&host).unwrap();
    assert!(typing_blocked(&mut plugin, 12));
    assert!(!typing_blocked(&mut plugin, 34));

    values.set(&plugin, "except-channels", "56,x");
    plugin.settings_changed(&host).unwrap();
    assert_blocked_everywhere(&mut plugin);
    assert_one_warning(&values, SETTING, "56,x");

    values.set(&plugin, "except-channels", "56");
    plugin.settings_changed(&host).unwrap();
    assert!(!typing_blocked(&mut plugin, 56));
    assert_eq!(values.take_logs(), []);
}

#[test]
fn a_setting_the_host_cannot_give_blocks_everywhere() {
    let values = FakeHost::default();
    let mut plugin = SilentTyping::new();
    plugin
        .enable(&PluginHost::without_settings(&values))
        .unwrap();
    assert_blocked_everywhere(&mut plugin);
    assert_one_warning(&values, SETTING, "");
}

#[test]
fn declares_what_it_uses() {
    let plugin = SilentTyping::new();
    let manifest = plugin.manifest();
    assert_eq!(manifest.id.as_str(), "silent-typing");
    assert!(manifest.required_sites.iter().eq([&SiteId::Typing]));
    assert!(manifest.permissions.iter().eq([&Permission::Typing]));
}

proptest! {
    #![proptest_config(repeatable())]

    /// A channel passes only when the whole list was taken and names it.
    #[test]
    fn any_list_lets_through_only_what_it_names(
        list in prop_oneof![any::<String>(), "([0-9]{1,24}|,| |x){0,20}"]
    ) {
        let (mut plugin, values) = with_list(&list);
        let warned = !values.take_logs().is_empty();
        let named: Vec<u64> = list
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter_map(|word| word.parse().ok())
            .collect();
        for channel in named.into_iter().chain([7]) {
            let named_here = list.split(|c: char| c == ',' || c.is_whitespace())
                .any(|word| word.bytes().all(|b| b.is_ascii_digit()) && word.parse() == Ok(channel));
            let expected_pass = !warned && named_here && channel > 0;
            prop_assert_eq!(!typing_blocked(&mut plugin, channel), expected_pass);
        }
    }
}
