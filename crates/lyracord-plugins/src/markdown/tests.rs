//! The scan takes a bounded number of steps per byte, whatever the message holds.

use super::Scanner;

/// `unit` repeated to about `length` bytes, between `prefix` and `suffix`.
fn fill(prefix: &str, unit: &str, suffix: &str, length: usize) -> String {
    let count = length.saturating_sub(prefix.len() + suffix.len()) / unit.len();
    format!("{prefix}{}{suffix}", unit.repeat(count))
}

/// Inputs that made an earlier scan rescan what it had read, and others built the same way.
fn hard_inputs(length: usize) -> Vec<String> {
    let prefix = format!("https://youtu.be/{}?", "a".repeat(length / 3));
    let mut inputs = vec![
        fill("https://youtu.be/v?", "si.&", "si=x", length),
        fill(&prefix, "si)&", "si=x", length),
        fill(&prefix, ")", "", length),
        fill("_ ", "https://x.io/?si=a_&", "", length),
        fill("https://x.io/?", "[](", "utm_source=1", length),
        fill("**", "https://a.com/x*", "", length),
        fill("", "https://a.com/x`", "", length),
        fill("", "\\`", "", length),
        "`".repeat(length),
    ];
    for unit in [
        "https://x.io/?utm_source=abc&id=2 ",
        "`14:30` ",
        "`` ` ",
        "``` `` ` ",
        "```a\n",
        "```js\n``",
        "[a](https://x.io/?utm_source=1)",
        "[https://a](",
        "<https://x.io/?a",
        "||https://x.io/?utm_source=1",
        "_https://a_",
        "](https://a.com/?utm_source=x",
        "https://",
    ] {
        inputs.push(fill("", unit, "", length));
    }
    inputs
}

/// Pieces of markdown and links that make the scan look ahead.
const PIECES: [&str; 20] = [
    "*",
    "**",
    "_",
    "__",
    "||",
    "~~",
    "[",
    "](",
    "]",
    ")",
    "(",
    "<",
    ">",
    "\\",
    "`",
    "http://x",
    "https://a.co",
    "?si=1&",
    ".",
    "x",
];

/// Inputs that combine two or three pieces, drawn with a fixed seed.
fn combined_inputs(length: usize) -> Vec<String> {
    let mut state: u64 = 0x005e_ed0f_1a2c;
    let mut draw = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        PIECES[usize::try_from(state % 20).unwrap_or(0)]
    };
    let mut inputs = vec![
        fill("*[", "http://x*", "](x)", length),
        fill("||[", "https://a.co||", "", length),
    ];
    for count in [2, 2, 3, 3].into_iter().cycle().take(64) {
        let pieces: Vec<&str> = (0..count).map(|_| draw()).collect();
        let unit = format!("{}https://a.co/?si=1{}", pieces.concat(), pieces[0]);
        inputs.push(fill(pieces[1], &unit, pieces[count - 1], length));
        inputs.push(fill(&pieces.concat(), "http://x", &pieces.concat(), length));
    }
    inputs
}

#[test]
fn work_grows_with_the_length_only() {
    for length in [2_000, 4_000, 8_000, 16_000] {
        for input in hard_inputs(length)
            .into_iter()
            .chain(combined_inputs(length))
        {
            let (_, work) = Scanner::new(&input).run();
            assert!(
                work <= 8 * input.len().max(1),
                "{work} steps for {} bytes starting {:?}",
                input.len(),
                &input[..40.min(input.len())]
            );
        }
    }
}
