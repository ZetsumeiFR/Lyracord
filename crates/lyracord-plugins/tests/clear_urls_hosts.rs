//! ClearURLs edits a link only when its host is valid and its escapes are well formed.

mod common;

use common::{assert_cleans, assert_unchanged};

#[test]
fn malformed_links_stay() {
    assert_unchanged(&[
        "",
        "no links, utm_source=1",
        "https://",
        "https://?utm_source=1",
        "https:///path?utm_source=1",
        "htp://a.com/?utm_source=1",
        "https:/a.com/?utm_source=1",
        "a.com/?utm_source=1",
        "https://[broken?utm_source=1",
        "https://a.com:port/?utm_source=1",
        "https://a{b}.com/?utm_source=1",
        "https://a%zz/?utm_source=1",
        "https://[::::]/?utm_source=x",
        "https://[bad]/?utm_source=x",
        "https://[v1.x]/?utm_source=x",
        "https://[::1]x/?utm_source=x",
        "https://a.com:65536/?utm_source=x",
        "https://a.com:/?utm_source=x",
        "https://a.com:+80/?utm_source=x",
        "https://999.1.1.1/?utm_source=x",
        "https://1.2.3/?utm_source=x",
        "https://a..com/?utm_source=x",
        "https://.a.com/?utm_source=x",
        "https://a.com\\x/?utm_source=x",
        "https://a@b@c.com/?utm_source=x",
        // Not names that DNS allows.
        "https://-a.com/?utm_source=x",
        "https://a-.com/?utm_source=x",
        "https://a_b.com/?utm_source=x",
        "https://a.com../?utm_source=x",
        // Punycode that does not decode to a valid name.
        "https://xn--.com/?utm_source=x",
        "https://xn--a.com/?utm_source=x",
        "https://xn--invalid-.example/?utm_source=x",
        "https://XN--A.com/?utm_source=x",
        // Names that browsers read as numbers but are no IPv4 address.
        "https://0x100000000/?utm_source=x",
        "https://0x7f.0.0.1/?utm_source=x",
        "https://1.2.3.04/?utm_source=x",
        "https://4294967296/?utm_source=x",
        // The same after IDNA maps full-width dots and digits.
        "https://999\u{3002}1\u{3002}1\u{3002}1/?utm_source=x",
        "https://x.\u{ff11}/?utm_source=x",
        "https://0x\u{ff11}00000000/?utm_source=x",
        // Escapes that are not two hexadecimal digits, anywhere in the link.
        "https://a.com/%ZZ?utm_source=x",
        "https://foo.com/?utm_source=%G1&fbclid=z",
        "https://a.com/?utm_source=x#%zz",
        "https://a.com/?utm_source=x&q=%",
        // Not a value: prose glued to the link.
        "https://youtu.be/1234?si=Z...Any thoughts?",
    ]);
}

#[test]
fn valid_hosts_are_cleaned() {
    let long_label = format!("https://{}.example/?utm_source=x", "a".repeat(63));
    let long_kept = format!("https://{}.example/", "a".repeat(63));
    let too_long = format!("https://{}.example/?utm_source=x", "a".repeat(64));
    assert_cleans(&[
        (
            "https://xn--bcher-kva.example/?utm_source=x",
            "https://xn--bcher-kva.example/",
        ),
        (
            "https://bücher.example/?utm_source=x",
            "https://bücher.example/",
        ),
        (
            "https://東京.jp/p?utm_source=x&a=1",
            "https://東京.jp/p?a=1",
        ),
        (
            "https://a-b.c0m.example/?utm_source=x",
            "https://a-b.c0m.example/",
        ),
        ("https://123.example/?utm_source=x", "https://123.example/"),
        (
            "https://127.0.0.1:8080/?utm_source=x",
            "https://127.0.0.1:8080/",
        ),
        (
            "https://[2001:db8::1]/?utm_source=x",
            "https://[2001:db8::1]/",
        ),
        ("https://a.com/?utm_campaign=v2.1", "https://a.com/"),
        (long_label.as_str(), long_kept.as_str()),
    ]);
    assert_unchanged(&[
        too_long.as_str(),
        // A dot before a letter may be a sentence typed against the link: the accepted loss.
        "https://a.com/?utm_campaign=spring.sale",
    ]);
}
