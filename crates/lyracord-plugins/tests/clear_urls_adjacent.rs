//! ClearURLs never judges one address by the host of another.

mod common;

use common::{assert_cleans, assert_unchanged, clean};

#[test]
fn a_second_address_in_one_word_keeps_the_word_whole() {
    assert_unchanged(&[
        "https://youtu.be/abcdef12345,https://example.com/search?si=42&id=1",
        "https://youtu.be/abcdef12345[more](https://b.test/?si=1)",
        "https://youtu.be/v?si=x,https://b.test/?k=1&si=7",
        "https://example.com/search?si=42&id=1,https://youtu.be/abcdef12345?si=x",
        "https://b.test/?k=1&si=7;https://youtu.be/v?si=x",
        "https://a.com/?utm_source=x;https://b.com/?id=1",
        "https://a.comhttps://b.com/?utm_source=x",
        "https://https://a.com/?utm_source=x",
        "[t](https://a.com/?utm_source=1)[u](https://b.com/?utm_source=2)",
        // An address inside a path or a raw query value.
        "https://web.archive.org/web/2020/https://example.com/?utm_source=x",
        "https://a.com/?next=https://b.com/&utm_source=x",
        "https://a.com/?u=ftp://x&utm_source=1",
        "ftp://a.com/https://b.com/?utm_source=x",
        "https://a/b,https://y.io/?utm_source=x",
        "whatsapp://send?text=https://youtu.be/abcdef12345?si=abc",
        "tg://msg_url?url=https://example.com/page?utm_source=test",
        "ftp://files.example.org/export,https://example.com/?utm_source=x",
        "[ftp://files.example.org/export](https://example.com/?utm_source=x)",
        "x(ftp://a=(https://b.com/?utm_source=x",
        "see:https://b.com/?utm_source=x",
    ]);
}

/// Another scheme earlier in the word, glued by any character, in either order.
#[test]
fn an_earlier_address_of_any_scheme_keeps_the_word_whole() {
    let mut checked = 0;
    for prefix in [
        "whatsapp://send?text=",
        "tg://msg_url?url=",
        "obsidian://new?content=",
        "ftp://a.org/file,",
        "s3://bucket/logs;",
        "steam://openurl/",
        "https://a.org/?next=",
    ] {
        for inner in [
            "http://example.com/?utm_source=x",
            "https://youtu.be/abcdef12345?si=abc",
            "HTTPS://WWW.YOUTUBE.COM/watch?v=1&si=x",
        ] {
            let suffix = prefix.trim_end_matches(['=', ',', ';', '/']);
            assert_unchanged(&[
                format!("{prefix}{inner}").as_str(),
                format!("{inner},{suffix}").as_str(),
            ]);
            checked += 1;
        }
    }
    assert_eq!(checked, 21);
}

#[test]
fn separated_or_encoded_addresses_are_cleaned() {
    assert_cleans(&[
        (
            "whatsapp://send?text=hi https://example.com/?utm_source=x",
            "whatsapp://send?text=hi https://example.com/",
        ),
        (
            "<whatsapp://x><https://example.com/?utm_source=x>",
            "<whatsapp://x><https://example.com/>",
        ),
        (
            "whatsapp://x`y`https://example.com/?utm_source=x",
            "whatsapp://x`y`https://example.com/",
        ),
        (
            "https://a.com/?next=whatsapp%3A%2F%2Fx&utm_source=x",
            "https://a.com/?next=whatsapp%3A%2F%2Fx",
        ),
        (
            "https://youtu.be/v?si=x https://b.test/?k=1&si=7",
            "https://youtu.be/v https://b.test/?k=1&si=7",
        ),
        (
            "<https://youtu.be/v?si=x><https://b.test/?si=7>",
            "<https://youtu.be/v><https://b.test/?si=7>",
        ),
        (
            "https://a.com/?next=https%3A%2F%2Fb.com%2F&utm_source=x",
            "https://a.com/?next=https%3A%2F%2Fb.com%2F",
        ),
    ]);
}

/// A first link with a key only its own site lists, then an unlisted site with that key.
#[test]
fn site_keys_never_reach_the_next_address() {
    let sites = [
        ("https://youtu.be/abcdef12345", "si"),
        ("https://www.youtube.com/watch?v=1", "si"),
        ("https://open.spotify.com/track/1", "si"),
        ("https://www.instagram.com/p/1/", "igsh"),
        ("https://instagram.com/p/1/", "igshid"),
    ];
    let mut checked = 0;
    for (first, key) in sites {
        for separator in [",", ";", "[read](", " ", "\n"] {
            for first_query in [false, true] {
                for position in 0..3 {
                    let glue = if first.contains('?') { '&' } else { '?' };
                    let tracked = if first_query {
                        format!("{first}{glue}{key}=x")
                    } else {
                        first.to_owned()
                    };
                    let mut fields = vec!["id=1".to_owned(), "v=2".to_owned()];
                    fields.insert(position, format!("{key}=kept"));
                    let second = format!("https://example.net/p?{}", fields.join("&"));
                    let text = format!("{tracked}{separator}{second}");
                    let expected = if separator.trim().is_empty() {
                        format!("{first}{separator}{second}")
                    } else {
                        text.clone()
                    };
                    assert_eq!(clean(&text), expected, "input: {text:?}");
                    checked += 1;
                }
            }
        }
    }
    assert_eq!(checked, 150);
}
