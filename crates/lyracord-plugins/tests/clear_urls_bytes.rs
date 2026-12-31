//! Byte by byte, cleaning only takes listed fields out of a message.

mod common;

use common::{repeatable, send};
use lyracord_api::MessageKind;
use lyracord_plugins::ClearUrls;
use proptest::prelude::*;

/// Every name in the rule table, site rules included.
const NAMES: [&str; 25] = [
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "utm_id",
    "utm_source_platform",
    "utm_creative_format",
    "utm_marketing_tactic",
    "gclid",
    "gbraid",
    "wbraid",
    "dclid",
    "fbclid",
    "msclkid",
    "ttclid",
    "twclid",
    "yclid",
    "mc_cid",
    "mc_eid",
    "_hsenc",
    "_hsmi",
    "si",
    "igsh",
    "igshid",
];

fn clean(text: &str) -> String {
    send(&mut ClearUrls::new(), MessageKind::New, text)
}

/// The text split before and after each `?`, `&` and `#`.
fn units(text: &str) -> Vec<&str> {
    let mut units = Vec::new();
    let mut start = 0;
    for (at, _) in text.match_indices(['?', '&', '#']) {
        if start < at {
            units.push(&text[start..at]);
        }
        units.push(&text[at..=at]);
        start = at + 1;
    }
    if start < text.len() {
        units.push(&text[start..]);
    }
    units
}

fn is_separator(unit: &str) -> bool {
    unit == "?" || unit == "&"
}

/// A listed name, alone or with a value of letters, digits, `-._+` and `%`.
fn is_listed_field(unit: &str) -> bool {
    let (name, value) = unit.split_once('=').unwrap_or((unit, ""));
    NAMES.contains(&name)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._+%".contains(&byte))
}

/// Whether the rest of a unit, after a field taken out of its start, may lie outside the link:
/// punctuation Discord leaves out of a link, markdown that closes around it, or a byte no plain
/// value holds. The tables in `clear_urls.rs` pin which of these the plugin keeps.
fn is_outside_value(rest: &str) -> bool {
    let ends_value = |text: &str| {
        text.bytes()
            .next()
            .is_none_or(|byte| !byte.is_ascii_alphanumeric() && !b"-._+%".contains(&byte))
    };
    ends_value(rest) || ends_value(rest.trim_start_matches(|c: char| ".,:;\"')]_*~|".contains(c)))
}

/// Whether `output` is `input` without some runs of units, each run made of listed fields and
/// the `?` and `&` around them, and holding at least one field. A run may end inside a unit when
/// the rest of that unit stays and cannot belong to the field.
fn only_listed_fields_removed(input: &str, output: &str) -> bool {
    const OUTSIDE: usize = 0;
    const SEPARATORS_ONLY: usize = 1;
    const WITH_FIELD: usize = 2;
    let units = units(input);
    let width = output.len() + 1;
    // done[unit][output byte][state]: the rest of the input can give the rest of the output.
    let mut done = vec![[false; 3]; (units.len() + 1) * width];
    for state in [OUTSIDE, WITH_FIELD] {
        done[units.len() * width + output.len()][state] = true;
    }
    for (index, unit) in units.iter().enumerate().rev() {
        for at in (0..=output.len()).rev() {
            for state in [OUTSIDE, SEPARATORS_ONLY, WITH_FIELD] {
                let next = |at: usize, state: usize| done[(index + 1) * width + at][state];
                let kept = state != SEPARATORS_ONLY
                    && output.as_bytes()[at..].starts_with(unit.as_bytes())
                    && next(at + unit.len(), OUTSIDE);
                let removed = if is_separator(unit) {
                    next(at, state.max(SEPARATORS_ONLY))
                } else {
                    is_listed_field(unit) && next(at, WITH_FIELD)
                };
                let split = !is_separator(unit)
                    && unit.char_indices().skip(1).any(|(cut, _)| {
                        let rest = &unit[cut..];
                        is_listed_field(&unit[..cut])
                            && is_outside_value(rest)
                            && output.as_bytes()[at..].starts_with(rest.as_bytes())
                            && next(at + rest.len(), OUTSIDE)
                    });
                done[index * width + at][state] = kept || removed || split;
            }
        }
    }
    done[0][OUTSIDE]
}

#[test]
fn the_checker_refuses_other_changes() {
    for (input, output) in [
        (
            "https://a.com/?utm_source=x&id=1",
            "https://a.com/?utm_source=x&id=2",
        ),
        (
            "https://a.com/?id=1&utm_source=x",
            "https://a.com/?id=1&utm_source=",
        ),
        ("https://a.com/?q=%2B&utm_source=x", "https://a.com/?q=+"),
        ("https://a.com/?id=1&k=2", "https://a.com/?id=1k=2"),
        ("https://a.com/?id=1", "https://a.com/"),
        ("https://a.com/?utm_source=x1", "https://a.com/1"),
        ("https://a.com/?utm_source=x_y", "https://a.com/_y"),
        ("https://a.com/?utm_source=x;y&k", "https://a.com/?k"),
    ] {
        assert!(!only_listed_fields_removed(input, output), "{output:?}");
    }
    assert!(only_listed_fields_removed(
        "https://a.com/?a=1&utm_source=x&b",
        "https://a.com/?a=1&b"
    ));
    assert!(only_listed_fields_removed(
        "https://a.com/?utm_source=x.",
        "https://a.com/."
    ));
}

fn link() -> impl Strategy<Value = String> {
    let host = prop::sample::select(vec![
        "a.com",
        "youtu.be",
        "www.youtube.com",
        "[::1]:80",
        "u@a.com",
        "a.com:65536",
        "[bad]",
        "1.2.3.4",
    ]);
    let path = prop::sample::select(vec!["", "/", "/p", "/x.", "/a_(b)", "/%2B"]);
    let name = prop::sample::select(vec![
        "utm_source",
        "fbclid",
        "si",
        "igsh",
        "id",
        "t",
        "utm_sourcex",
        "",
    ]);
    let value = prop::sample::select(vec![
        "", "=", "=x", "=1", "=a%2Bb", "=%2b", "=x_", "=x.", "=a;b", "=(2)", "=%zz", "=é", "=a+b",
    ]);
    let field = (name, value).prop_map(|(name, value)| format!("{name}{value}"));
    let fragment = prop::sample::select(vec!["", "#f", "#%2B", "#a&utm_source=x"]);
    (
        prop::sample::select(vec!["https://", "HTTP://"]),
        host,
        path,
        prop::collection::vec(field, 1..5),
        fragment,
    )
        .prop_map(|(scheme, host, path, fields, fragment)| {
            format!("{scheme}{host}{path}?{}{fragment}", fields.join("&"))
        })
}

/// Links mixed with what can stand around them.
fn message() -> impl Strategy<Value = String> {
    let around = prop::sample::select(vec![
        " ", "\n", "`", "``", "```", "\\", "<", ">", "(", ")", "[", "]", "](", "|", "||", "*",
        "**", "_", "__", "~~", ".", ",", ";", "\"", "'", "!", "。", "é", "🙂", "x", "&", "?",
    ])
    .prop_map(str::to_owned);
    prop::collection::vec(prop_oneof![2 => link(), 3 => around], 0..12)
        .prop_map(|pieces| pieces.concat())
}

proptest! {
    #![proptest_config(repeatable())]

    #[test]
    fn only_listed_fields_disappear(text in message()) {
        let cleaned = clean(&text);
        prop_assert!(only_listed_fields_removed(&text, &cleaned), "{:?} -> {:?}", text, cleaned);
    }

    #[test]
    fn cleaning_twice_equals_cleaning_once(text in prop_oneof![message(), any::<String>()]) {
        let once = clean(&text);
        prop_assert_eq!(clean(&once), once);
    }

    #[test]
    fn text_without_a_link_never_changes(text in prop_oneof![message(), any::<String>()]) {
        let text = text.replace("://", ":/");
        prop_assert_eq!(clean(&text), text);
    }
}
