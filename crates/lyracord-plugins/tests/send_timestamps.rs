mod common;

use common::{clock, repeatable, send};
use lyracord_api::{MessageKind, Permission, Plugin};
use lyracord_plugins::SendTimestamps;
use proptest::prelude::*;

/// Noon on 2026-12-31 in Paris.
const NOW: &str = "2026-12-31T11:00:00Z";

fn convert_at(instant: &str, zone: &str, text: &str) -> String {
    let mut plugin = SendTimestamps::new(clock(instant, zone));
    send(&mut plugin, MessageKind::New, text)
}

fn convert(text: &str) -> String {
    convert_at(NOW, "Europe/Paris", text)
}

#[test]
fn converts_backticked_times() {
    for (input, expected) in [
        ("`14:30`", "<t:1798723800:t>"),
        ("see you at `14:30`.", "see you at <t:1798723800:t>."),
        ("`2027-01-05 14:30`", "<t:1799155800:f>"),
        ("`00:00``x`", "`00:00``x`"),
        ("`9:05`", "<t:1798704300:t>"),
        (
            "à `14:30` ou `2027-01-05 14:30` 🙂",
            "à <t:1798723800:t> ou <t:1799155800:f> 🙂",
        ),
    ] {
        assert_eq!(convert(input), expected, "input: {input:?}");
    }
}

#[test]
fn edits_are_converted_too() {
    let mut plugin = SendTimestamps::new(clock(NOW, "Europe/Paris"));
    assert_eq!(
        send(&mut plugin, MessageKind::Edit, "`14:30`"),
        "<t:1798723800:t>"
    );
    assert!(
        plugin
            .manifest()
            .permissions
            .iter()
            .eq([&Permission::MessageSend, &Permission::MessageEdit])
    );
}

#[test]
fn a_time_alone_means_today_where_the_user_is() {
    // Already 2027-01-06 in Paris, still 2027-01-05 in UTC.
    let late = "2027-01-05T23:30:00Z";
    assert_eq!(
        convert_at(late, "Europe/Paris", "`14:30`"),
        "<t:1799242200:t>"
    );
    assert_eq!(convert_at(late, "UTC", "`14:30`"), "<t:1799159400:t>");
}

#[test]
fn daylight_saving_changes() {
    for (zone, input, expected) in [
        // A time the clocks skip does not exist and stays as typed.
        ("Europe/Paris", "`2027-03-28 02:00`", "`2027-03-28 02:00`"),
        ("Europe/Paris", "`2027-03-28 02:30`", "`2027-03-28 02:30`"),
        ("Europe/Paris", "`2027-03-28 01:59`", "<t:1806195540:f>"),
        ("Europe/Paris", "`2027-03-28 03:00`", "<t:1806195600:f>"),
        // A time the clocks show twice means the first of the two.
        ("Europe/Paris", "`2027-10-31 02:30`", "<t:1824942600:f>"),
        (
            "America/New_York",
            "`2027-03-14 02:30`",
            "`2027-03-14 02:30`",
        ),
        ("America/New_York", "`2027-03-14 03:00`", "<t:1805007600:f>"),
        ("America/New_York", "`2027-11-07 01:30`", "<t:1825565400:f>"),
        // Half an hour of daylight saving.
        (
            "Australia/Lord_Howe",
            "`2027-10-03 02:15`",
            "`2027-10-03 02:15`",
        ),
        (
            "Australia/Lord_Howe",
            "`2027-04-04 01:45`",
            "<t:1806763500:f>",
        ),
    ] {
        assert_eq!(convert_at(NOW, zone, input), expected, "{zone} {input}");
    }
    // Today's skipped hour stays as typed as well.
    assert_eq!(
        convert_at("2027-03-28T10:00:00Z", "Europe/Paris", "`02:30`"),
        "`02:30`"
    );
}

#[test]
fn invalid_values_stay() {
    for input in [
        "",
        "``",
        "14:30",
        "`25:99`",
        "`24:00`",
        "`12:60`",
        "`14:3`",
        "`014:30`",
        "`:30`",
        "`14:`",
        "`+4:30`",
        "`14:+5`",
        "`14:30:00`",
        "` 14:30`",
        "`14:30 `",
        "`14h30`",
        "`１４:30`",
        "`2027-02-29 10:00`",
        "`2027-13-01 10:00`",
        "`2027-00-10 10:00`",
        "`2027-1-5 14:30`",
        "`27-01-05 14:30`",
        "`2027-01-05  14:30`",
        "`2027-01-05T14:30`",
        "`2027-01-05`",
        "`14:30 2027-01-05`",
        "`at 14:30`",
    ] {
        assert_eq!(convert(input), input, "input: {input:?}");
    }
}

#[test]
fn code_is_left_alone() {
    for input in [
        "```\n`14:30`\n```",
        "```14:30```",
        "```js\nat(`14:30`)\n```",
        "``14:30``",
        "`` `14:30` ``",
        "\\`14:30\\`",
        "`a `14:30`",
        "https://a.com/`14:30`",
        "https://example.com/?utm_source=x```txt\n`14:30`\n```",
        "https://example.com/?a=1,```\n`14:30`\n```",
        "```\n``` `14:30` ```",
        "````\n`14:30`\n```",
        "``14:30`",
        "`14:30``",
        "[`14:30`](https://a.com/)",
        "` `14:30",
    ] {
        assert_eq!(convert(input), input, "input: {input:?}");
    }
}

#[test]
fn long_fences_protect_their_body() {
    for ticks in [4, 7, 14, 21] {
        let fence = "`".repeat(ticks);
        let open = format!("{fence}txt\n`14:30`");
        let closed = format!("{open}\n{fence}");
        let after = format!("{closed} `14:30`");
        assert_eq!(convert(&after), format!("{closed} <t:1798723800:t>"));
        for input in [open, closed] {
            assert_eq!(convert(&input), input);
        }
    }
}

proptest! {
    #![proptest_config(repeatable())]

    #[test]
    fn text_without_a_backtick_never_changes(text in "[^`]*") {
        prop_assert_eq!(convert(&text), text);
    }

    #[test]
    fn any_text_is_accepted_and_a_second_pass_finds_nothing(
        text in prop_oneof![
            any::<String>(),
            "(`|```|\\\\| |\n|[0-9]{1,4}|:|-|é){0,40}",
        ]
    ) {
        let once = convert(&text);
        prop_assert_eq!(convert(&once), once);
    }
}
