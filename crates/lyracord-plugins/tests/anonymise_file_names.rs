mod common;

use common::{
    FakeHost, PluginHost, assert_one_warning, naming_plugin as plugin, rename, repeatable, upload,
    with_style,
};
use lyracord_api::{Plugin, SiteId};
use proptest::prelude::*;

#[test]
fn the_spoiler_prefix_stays() {
    for (name, expected) in [
        ("SPOILER_photo.png", "SPOILER_00000000.png"),
        ("SPOILER_b.tar.gz", "SPOILER_00000000.tar.gz"),
        ("SPOILER_.env", "SPOILER_00000000"),
        ("SPOILER_", "SPOILER_00000000"),
        ("spoiler_x.png", "00000000.png"),
        ("x_SPOILER_.png", "00000000.png"),
    ] {
        assert_eq!(
            rename(&FakeHost::default(), name),
            expected,
            "name: {name:?}"
        );
    }
}

#[test]
fn an_empty_name_gets_a_safe_one() {
    assert_eq!(rename(&FakeHost::default(), ""), "00000000");
    assert_eq!(rename(&with_style("fixed"), ""), "file");
    assert_eq!(rename(&with_style("timestamp"), ""), "1798714800000");
}

#[test]
fn every_upload_draws_again() {
    let values = FakeHost::default();
    let mut plugin = plugin();
    assert_eq!(upload(&mut plugin, &values, "a.png"), "00000000.png");
    assert_ne!(upload(&mut plugin, &values, "a.png"), "00000000.png");
}

#[test]
fn a_fixed_word() {
    for (word, expected) in [("file", "file.png"), ("Zoë 東京_1-x", "Zoë 東京_1-x.png")] {
        let values = with_style("fixed");
        values.set(&plugin(), "word", word);
        assert_eq!(rename(&values, "photo.png"), expected);
    }
    assert_eq!(
        rename(&with_style("fixed"), "SPOILER_photo.tar.gz"),
        "SPOILER_file.tar.gz"
    );
}

#[test]
fn a_timestamp() {
    assert_eq!(
        rename(&with_style("timestamp"), "photo.png"),
        "1798714800000.png"
    );
}

#[test]
fn a_word_that_could_change_the_path_or_type_falls_back_to_random() {
    let too_long = "a".repeat(33);
    for word in [
        "",
        " ",
        "a/b",
        "../x",
        "a\\b",
        ".",
        "..",
        "bad.word",
        "a.exe",
        "a\0",
        "a\nb",
        "a\u{202e}b",
        "C:x",
        too_long.as_str(),
    ] {
        let values = with_style("fixed");
        let mut plugin = plugin();
        values.set(&plugin, "word", word);
        let host = PluginHost::new(&values, &plugin);
        plugin.enable(&host).unwrap();
        assert_one_warning(&values, "Word", word);
        assert_eq!(upload(&mut plugin, &values, "photo.png"), "00000000.png");
        plugin.settings_changed(&host).unwrap();
        assert_one_warning(&values, "Word", word);
        assert_eq!(upload(&mut plugin, &values, "photo.png"), "10000000.png");
    }
}

#[test]
fn settings_the_host_cannot_give_fall_back_to_random() {
    let values = FakeHost::default();
    let mut plugin = plugin();
    plugin
        .enable(&PluginHost::without_settings(&values))
        .unwrap();
    assert_one_warning(&values, "New name", "");
    assert_eq!(upload(&mut plugin, &values, "photo.png"), "00000000.png");
}

#[test]
fn an_unused_word_does_not_matter() {
    let values = FakeHost::default();
    values.set(&plugin(), "word", "a/b");
    assert_eq!(rename(&values, "photo.png"), "00000000.png");
    assert_eq!(values.take_logs(), []);
}

#[test]
fn declares_what_it_uses() {
    let plugin = plugin();
    let manifest = plugin.manifest();
    assert_eq!(manifest.id.as_str(), "anonymise-file-names");
    assert!(manifest.required_sites.iter().eq([&SiteId::UploadName]));
}

proptest! {
    #![proptest_config(repeatable())]

    #[test]
    fn any_name_gives_a_bounded_plain_name(
        name in prop_oneof![any::<String>(), "(SPOILER_|\\.|tar|a|/|\\\\| |é|猫){0,20}"]
    ) {
        let new = rename(&FakeHost::default(), &name);
        let rest = new.strip_prefix("SPOILER_").unwrap_or(&new);
        prop_assert!(!rest.is_empty());
        prop_assert!(!new.contains(['/', '\\']));
        prop_assert!(!new.chars().any(char::is_control));
        prop_assert!(new.chars().count() <= 64);
        prop_assert_eq!(new.starts_with("SPOILER_"), name.starts_with("SPOILER_"));
    }

    #[test]
    fn any_word_is_taken_or_replaced_by_random(word in any::<String>()) {
        let values = with_style("fixed");
        let mut plugin = plugin();
        values.set(&plugin, "word", &word);
        let host = PluginHost::new(&values, &plugin);
        plugin.enable(&host).unwrap();
        let new = upload(&mut plugin, &values, "x.png");
        if values.take_logs().is_empty() {
            prop_assert_eq!(new, format!("{word}.png"));
            prop_assert!(!word.contains(['/', '\\', '.']));
        } else {
            prop_assert_eq!(new, "00000000.png");
        }
    }
}
