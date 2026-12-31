//! ClearURLs next to code, markdown and text in other scripts.

mod common;

use common::{assert_cleans, assert_unchanged};

#[test]
fn code_is_left_alone() {
    assert_unchanged(&[
        "`https://a.com/?utm_source=1`",
        "run `curl https://a.com/?utm_source=1` now",
        "```\nhttps://a.com/?utm_source=1\n```",
        "```sh\ncurl 'https://a.com/?utm_source=1'\n```",
        "text ```https://a.com/?utm_source=1``` text",
        "``a ` https://a.com/?utm_source=1``",
        "``https://a.com/?utm_source=1`",
        "`line\nhttps://a.com/?utm_source=1`",
        "```\n`\nhttps://a.com/?utm_source=1\n```",
        "```\n``` https://a.com/?utm_source=1 ```",
        "````\nhttps://a.com/?utm_source=1\n```",
        "```js\n```https://a.com/?utm_source=1```",
        // Code that nothing closes protects the rest of the message.
        "` https://a.com/?utm_source=1",
        "``` https://a.com/?utm_source=1",
        "`` https://a.com/?utm_source=1 `",
        "`````` https://a.com/?utm_source=1 `````",
        // A link glued to backticks: Discord may read either one.
        "https://a.com/` https://a.com/?utm_source=1 `",
        "https://example.com/?utm_source=x```sh\nhttps://example.com/?utm_source=x\n```",
        "https://example.com/?utm_source=x,`code https://example.com/?utm_source=x here`",
        "https://a.com/?utm_source=x`",
    ]);
    assert_cleans(&[
        (
            "`https://a.com/?utm_source=1` https://a.com/?utm_source=1 ```\nx\n```",
            "`https://a.com/?utm_source=1` https://a.com/ ```\nx\n```",
        ),
        ("\\` https://a.com/?utm_source=1", "\\` https://a.com/"),
        ("\\` https://a.com/?utm_source=1 `", "\\` https://a.com/ `"),
        (
            "`a` https://a.com/?utm_source=1 ``b``",
            "`a` https://a.com/ ``b``",
        ),
    ]);
}

#[test]
fn long_fences_protect_their_body() {
    for ticks in [4, 6, 7, 8, 14, 21] {
        let fence = "`".repeat(ticks);
        let open = format!("{fence}txt\nhttps://a.com/?utm_source=1");
        let closed = format!("{open}\n{fence}");
        let nested = format!("{fence}md\n```sh\nhttps://a.com/?utm_source=1\n```\n{fence}");
        assert_unchanged(&[open.as_str(), closed.as_str(), nested.as_str()]);
        // A run as long as the opener closes it; what follows is text again.
        let after = format!("{closed} https://b.com/?utm_source=2");
        let after_clean = format!("{closed} https://b.com/");
        assert_cleans(&[(after.as_str(), after_clean.as_str())]);
    }
}

#[test]
fn brackets_and_markdown_around_links() {
    assert_cleans(&[
        ("<https://a.com/?utm_source=1>", "<https://a.com/>"),
        ("<https://a.com/?utm_source=1>next", "<https://a.com/>next"),
        ("(https://a.com/?utm_source=1)", "(https://a.com/)"),
        (
            "(see https://a.com/?utm_source=1).",
            "(see https://a.com/).",
        ),
        (
            "[t](https://a.com/?utm_source=1) more",
            "[t](https://a.com/) more",
        ),
        (
            "[t](<https://a.com/?utm_source=1>)",
            "[t](<https://a.com/>)",
        ),
        (
            "[t](https://a.com/?utm_source=1 \"title\")",
            "[t](https://a.com/ \"title\")",
        ),
        (
            "https://a.org/wiki/A_(b)?utm_source=1&k=2",
            "https://a.org/wiki/A_(b)?k=2",
        ),
        ("\"https://a.com/?utm_source=1\"", "\"https://a.com/\""),
        ("'https://a.com/?utm_source=1',", "'https://a.com/',"),
        (
            "||https://a.com/?id=1&utm_source=x||",
            "||https://a.com/?id=1||",
        ),
        (
            "||https://a.com/?utm_source=x||secret",
            "||https://a.com/||secret",
        ),
        ("||https://a.com/?utm_source=x.||", "||https://a.com/.||"),
        ("**https://a.com/?utm_source=x**", "**https://a.com/**"),
        ("~~https://a.com/?utm_source=x~~.", "~~https://a.com/~~."),
        ("*https://a.com/?utm_source=x*", "*https://a.com/*"),
        ("_https://a.com/?utm_source=x_", "_https://a.com/_"),
        ("__https://a.com/?utm_source=x__", "__https://a.com/__"),
        ("> https://a.com/?utm_source=x", "> https://a.com/"),
    ]);
    // Markdown that may end the link somewhere else.
    assert_unchanged(&[
        // Two addresses in one word: nothing tells for sure where the first ends.
        "[https://a.com/?utm_source=1](https://b.com/?utm_source=2)",
        // Without its query, Discord would end this link before the `)`.
        "https://a.org/wiki/A_(b)?utm_source=1",
        "[t](https://a.com/?utm_source=1)more",
        "[t](https://a.com/?a=1\\&utm_source=1)",
        "_see https://a.com/?utm_source=x_",
        "__see https://a.com/?utm_source=x__",
        "|| see https://a.com/?a=1||&utm_source=x&b=2",
        "** see https://a.com/?a=1**&utm_source=x&b=2",
        "**bold**https://a.com/?utm_source=x**",
        "\\<https://a.com/?utm_source=1>x",
    ]);
}

#[test]
fn international_text_around_links() {
    assert_cleans(&[
        (
            "看看 https://a.com/?utm_source=x 好吗",
            "看看 https://a.com/ 好吗",
        ),
        (
            "「https://a.com/?utm_source=x&id=2」です",
            "「https://a.com/?id=2」です",
        ),
        (
            "https://ja.example.org/wiki/東京?utm_source=x",
            "https://ja.example.org/wiki/東京",
        ),
        (
            "https://bücher.example/?q=é&utm_source=x",
            "https://bücher.example/?q=é",
        ),
        (
            "مرحبا https://a.com/?fbclid=1 🙂",
            "مرحبا https://a.com/ 🙂",
        ),
        (
            "https://a.com/?utm_source=x\u{3000}次",
            "https://a.com/\u{3000}次",
        ),
    ]);
    // Discord takes text glued to a link into it, so the last field may hold that text.
    assert_unchanged(&[
        "https://a.com/?utm_source=xです",
        "https://a.com/?id=1&utm_source=x🙂",
        "見てhttps://a.com/?utm_source=x。次",
        "（https://a.com/?utm_source=x）",
        "https://a.com/?utm_source=x\u{85}y",
    ]);
}
