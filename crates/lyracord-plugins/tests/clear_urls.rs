mod common;

use common::{assert_cleans, assert_unchanged, clean, send};
use lyracord_api::MessageKind;
use lyracord_plugins::ClearUrls;

#[test]
fn new_and_edited_messages_are_cleaned() {
    for kind in [MessageKind::New, MessageKind::Edit] {
        let text = "https://example.com/?utm_source=x&id=1";
        assert_eq!(
            send(&mut ClearUrls::new(), kind, text),
            "https://example.com/?id=1"
        );
    }
}

#[test]
fn everything_but_the_removed_parameters_stays() {
    assert_cleans(&[
        ("https://a.com/p?utm_source=x", "https://a.com/p"),
        ("https://a.com?fbclid=x", "https://a.com"),
        ("HTTPS://A.com/P?gclid=1&Q=2", "HTTPS://A.com/P?Q=2"),
        (
            "http://a.com/?b=%20x+y&utm_medium=m&a=%2F&B",
            "http://a.com/?b=%20x+y&a=%2F&B",
        ),
        // Escapes stay as typed, in the kept fields, the path and the fragment.
        (
            "https://a.com/p%2Bq?q=a%2Bb&utm_source=a%2Bb&r=%2b+%20#%2B",
            "https://a.com/p%2Bq?q=a%2Bb&r=%2b+%20#%2B",
        ),
        (
            "https://a.com/?utm_source=x&id=1#utm_medium=2&s",
            "https://a.com/?id=1#utm_medium=2&s",
        ),
        ("https://a.com/?utm_source=x#frag", "https://a.com/#frag"),
        ("https://a.com:8443/?msclkid=1&x", "https://a.com:8443/?x"),
        ("https://[::1]:80/?yclid=1", "https://[::1]:80/"),
        (
            "https://u:p@a.com:65535/?utm_source=x",
            "https://u:p@a.com:65535/",
        ),
        ("https://1.2.3.4/?utm_source=x&a", "https://1.2.3.4/?a"),
    ]);
    assert_unchanged(&[
        "https://a.com/?utm_sourcex=1&xutm_source=2&UTM_SOURCE=3",
        "https://a.com/?utm%5Fsource=1",
        "https://a.com/#/route?utm_source=1",
        "https://a.com/utm_source=1&fbclid=2",
        "https://a.com/?q=utm_source",
        "https://a.com/?",
        "https://a.com/?&&",
    ]);
}

#[test]
fn every_listed_parameter_is_removed() {
    for name in [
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
    ] {
        let link = format!("https://a.com/?{name}=1&k=2");
        assert_eq!(clean(&link), "https://a.com/?k=2", "{name}");
    }
}

#[test]
fn repeated_and_empty_parameters() {
    assert_cleans(&[
        (
            "https://a.com/?utm_source=1&id=1&utm_source=2&id=1",
            "https://a.com/?id=1&id=1",
        ),
        (
            "https://a.com/?a=1&&utm_source=x&b=&",
            "https://a.com/?a=1&&b=&",
        ),
        ("https://a.com/?utm_source&a", "https://a.com/?a"),
        ("https://a.com/?utm_source=", "https://a.com/"),
        ("https://a.com/?&utm_source=x", "https://a.com/"),
    ]);
}

#[test]
fn site_parameters_are_removed_on_that_site_only() {
    assert_cleans(&[
        ("https://youtu.be/abc?si=x&t=5", "https://youtu.be/abc?t=5"),
        (
            "https://www.youtube.com/watch?v=1&si=x",
            "https://www.youtube.com/watch?v=1",
        ),
        (
            "https://music.YouTube.com:443/watch?si=x&v=1",
            "https://music.YouTube.com:443/watch?v=1",
        ),
        (
            "https://open.spotify.com/track/1?si=x",
            "https://open.spotify.com/track/1",
        ),
        (
            "https://www.instagram.com/p/1/?igsh=x",
            "https://www.instagram.com/p/1/",
        ),
        (
            "https://instagram.com./p/1/?igshid=x",
            "https://instagram.com./p/1/",
        ),
    ]);
    assert_unchanged(&[
        "https://a.com/?si=1&igsh=2&igshid=3",
        "https://youtube.com.evil.net/?si=1",
        "https://notyoutube.com/?si=1",
        "https://youtube.com@evil.net/?si=1",
        "https://evil.net/youtube.com?si=1",
        "https://youtube.com/?igsh=1",
        "https://instagram.com/?si=1",
    ]);
}

#[test]
fn several_links_in_one_message() {
    assert_cleans(&[(
        "a https://a.com/?utm_source=1 b https://b.com/?fbclid=2&x=1\nhttps://c.com/?gclid=3\r\n",
        "a https://a.com/ b https://b.com/?x=1\nhttps://c.com/\r\n",
    )]);
}

#[test]
fn neighbours_of_a_link_stay_whole() {
    assert_cleans(&[
        (
            "https://example.com/?utm_source=x https://youtu.be/abcdef12345?si=abcdefghijklmno_",
            "https://example.com/ https://youtu.be/abcdef12345",
        ),
        (
            "https://youtu.be/abc_?si=a&t=5 https://youtu.be/x_y?si=a_b",
            "https://youtu.be/abc_?t=5 https://youtu.be/x_y",
        ),
        (
            "https://a.com/?utm_source=x&id=1;b=2",
            "https://a.com/?id=1;b=2",
        ),
        (
            "https://a.com/?utm_source=x&a=1 https://b.com/?b=2&fbclid=y",
            "https://a.com/?a=1 https://b.com/?b=2",
        ),
        (
            "snake_case https://a.com/?utm_source=x_",
            "snake_case https://a.com/",
        ),
    ]);
    // Discord reads each as one link, or a field may hold more than a name and a value.
    assert_unchanged(&[
        "https://example.com/?utm_source=x,https://example.com/?id=1",
        "https://example.com/?utm_source=x[more](https://b.test/)",
        "https://example.com/?utm_source=x;id=1&x=3#p",
        "https://a.com/?utm_source=x;y&k=1",
        "https://a.com/?utm_source=x|y",
        "https://a.com/?utm_source=x~",
        "https://a.com/?utm_source=a=b",
        "https://a.com/?utm_source=%zz",
        "https://a.com/?utm_source=x!?",
        "https://a.com/?k=(1)&utm_source=(2)",
    ]);
    // Without the last field, Discord would end the link before a kept character.
    assert_unchanged(&[
        "https://a.com/?a=1.&utm_source=x",
        "https://a.com/x.?utm_source=1",
        "https://a.com/?a=1&b=)&utm_source=x",
    ]);
}

/// A value that may hold the user's words keeps the whole link as typed.
#[test]
fn typed_text_glued_to_a_value_keeps_the_link() {
    assert_unchanged(&[
        "https://youtu.be/abc?si=Z.Thanks for sharing",
        "https://youtu.be/abc?si=Z!Great",
        "https://youtu.be/abc?si=Z?Nice",
        "https://a.com/?utm_source=x,thanks",
        "https://a.com/?utm_source=x:see",
        "https://a.com/?utm_source=x;voilà",
        "https://a.com/?utm_source=x.Éric",
        "https://a.com/?id=1&utm_source=x.Ça va",
        "https://a.com/?utm_source=x.Привет",
        "https://a.com/?utm_source=xПривет",
        "https://a.com/?utm_source=x東京",
        "https://a.com/?utm_source=example.com",
        // A closing bracket or quote before the typed text.
        "https://youtu.be/abc?si=Z).Thanks",
        "https://youtu.be/abc?si=Z)Thanks",
        "https://youtu.be/abc?si=Z\".Thanks",
        "https://youtu.be/abc?si=Z'Thanks",
        "https://youtu.be/abc?si=Z.)Thanks",
        "https://a.com/?utm_source=x&utm_medium=y).Thanks",
        // With a second field that alone could go.
        "https://a.com/?fbclid=y&utm_source=xПривет",
        "https://a.com/?fbclid=y&utm_source=x)Thanks",
        "https://a.com/?fbclid=y&utm_source=x\"Thanks",
    ]);
    // Text glued to a kept value or a fragment is never removed, so the query is still cleaned.
    assert_cleans(&[
        (
            "https://a.com/?utm_source=x&id=1.Thanks",
            "https://a.com/?id=1.Thanks",
        ),
        (
            "https://a.com/?id=1&utm_source=x#top.Thanks",
            "https://a.com/?id=1#top.Thanks",
        ),
        (
            "https://a.com/?utm_source=x#top)Thanks",
            "https://a.com/#top)Thanks",
        ),
        (
            "https://a.com/?utm_source=x. Thanks",
            "https://a.com/. Thanks",
        ),
        ("https://a.com/?utm_source=x.1", "https://a.com/"),
    ]);
}

/// Each mark, with a letter after it in a listed value and a second field that alone could go,
/// in both orders: the whole link stays.
#[track_caller]
fn whole_link_stays_after(marks: &[&str]) {
    for mark in marks {
        let first = format!("https://a.com/?fbclid=1&utm_source=x{mark}Thanks");
        let last = format!("https://a.com/?utm_source=x{mark}Thanks&fbclid=1");
        assert_unchanged(&[first.as_str(), last.as_str()]);
    }
}

#[test]
fn any_closing_bracket_or_quote_before_a_letter_keeps_the_link() {
    // Unicode classes Pe, Pi and Pf, and the ASCII quotes.
    whole_link_stays_after(&[
        "）", "›", "“", "‘", "」", "』", "】", "〉", "》", "］", "｝", "❯", "⁆", "\"", "'",
    ]);
    assert_unchanged(&[
        "https://a.com/?fbclid=1&utm_source=x）Thanks",
        "https://a.com/?fbclid=1&utm_source=x›Merci",
        "„https://example.org/?utm_medium=email&utm_source=brief“Danke fürs Lesen",
        "（https://example.org/?utm_source=x&fbclid=z）Thanks for sharing",
    ]);
}

#[test]
fn sentence_marks_of_any_script_before_a_letter_keep_the_link() {
    whole_link_stays_after(&[
        "。", "！", "？", "，", "：", "；", "؟", "،", "؛", "।", "、", "︒", "﹗",
    ]);
    // Before a digit, a mark is no sign of typed text: only the listed field with it stays.
    assert_cleans(&[
        (
            "https://a.com/?fbclid=1&utm_source=x。1",
            "https://a.com/?utm_source=x。1",
        ),
        (
            "https://a.com/?fbclid=1&utm_source=x）1",
            "https://a.com/?utm_source=x）1",
        ),
    ]);
}

/// Ten links as people paste them, from the second gate review.
#[test]
fn ordinary_pastes_are_cleaned() {
    assert_cleans(&[
        (
            "https://youtu.be/Q7x_D83mKp_?si=ab_F8Hdu0M4H026_&t=83",
            "https://youtu.be/Q7x_D83mKp_?t=83",
        ),
        (
            "https://www.youtube.com/watch?v=KL7-Bj3uN8Q&list=PL02_nk58Ac&index=4&si=g1YKbw3JvOo9",
            "https://www.youtube.com/watch?v=KL7-Bj3uN8Q&list=PL02_nk58Ac&index=4",
        ),
        (
            "https://music.youtube.com/playlist?list=PLwX93Dz_za&si=mQ9z_w-2",
            "https://music.youtube.com/playlist?list=PLwX93Dz_za",
        ),
        (
            "https://open.spotify.com/track/1R8SK4JCD9g2azkI7XBy7T?si=174a443ef3a54688",
            "https://open.spotify.com/track/1R8SK4JCD9g2azkI7XBy7T",
        ),
        (
            "https://www.instagram.com/reel/D2wuv1-Bp3_/?igsh=YjgxZWFhZDUz",
            "https://www.instagram.com/reel/D2wuv1-Bp3_/",
        ),
        (
            "https://www.nytimes.com/2026/12/20/travel/paris.html?utm_source=newsletter&utm_medium=email#photos",
            "https://www.nytimes.com/2026/12/20/travel/paris.html#photos",
        ),
        (
            "https://www.google.com/maps/search/?api=1&query=Rue%20de%20Rivoli%2C%20Paris&gclid=Ad5-0x",
            "https://www.google.com/maps/search/?api=1&query=Rue%20de%20Rivoli%2C%20Paris",
        ),
        (
            "https://github.com/rust-lang/rust/issues?q=is%3Aissue+open&utm_campaign=update",
            "https://github.com/rust-lang/rust/issues?q=is%3Aissue+open",
        ),
        (
            "https://www.reddit.com/r/rust/comments/abc123/example/?utm_source=share&utm_medium=web3x&context=3",
            "https://www.reddit.com/r/rust/comments/abc123/example/?context=3",
        ),
        (
            "https://shop.example.com/products/camera?color=blue&fbclid=IwZXh0bgN7&size=M",
            "https://shop.example.com/products/camera?color=blue&size=M",
        ),
    ]);
}

#[test]
fn declares_what_it_uses() {
    use lyracord_api::{Permission, Plugin, SiteId};
    let plugin = ClearUrls::new();
    let manifest = plugin.manifest();
    assert_eq!(manifest.id.as_str(), "clear-urls");
    assert!(manifest.required_sites.iter().eq([&SiteId::MessageSend]));
    assert!(
        manifest
            .permissions
            .iter()
            .eq([&Permission::MessageSend, &Permission::MessageEdit])
    );
}
