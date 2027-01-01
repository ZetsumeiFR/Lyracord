//! Text that comes from a plugin. It can say anything, also what only Lyracord should say, so it is
//! never shown as it is.

/// One line of visible characters in the order in which they are written. It has no quotation mark,
/// so it cannot end a quotation.
pub fn clean(text: &str) -> String {
    let mut clean = String::with_capacity(text.len().min(1024));
    for one in text.chars() {
        // A line break is white space and a control character.
        if one.is_whitespace() {
            if !clean.is_empty() && !clean.ends_with(' ') {
                clean.push(' ');
            }
        } else if is_quotation_mark(one) {
            clean.push('\'');
        } else if !is_unseen(one) {
            clean.push(one);
        }
    }
    clean.truncate(clean.trim_end().len());
    clean
}

/// How every text of a plugin is shown: [clean](clean), at most `length` characters of it, and in
/// quotation marks.
pub fn quoted(text: &str, length: usize) -> String {
    let text = clean(text);
    match text.char_indices().nth(length) {
        Some((end, _)) => format!("\"{}...\"", &text[..end]),
        None => format!("\"{text}\""),
    }
}

fn is_quotation_mark(one: char) -> bool {
    matches!(
        one,
        '"' | '\u{ab}' | '\u{bb}' | '\u{2ba}' | '\u{2dd}' | '\u{2ee}' | '\u{5f4}'
            | '\u{201c}'..='\u{201f}' | '\u{2033}' | '\u{2036}' | '\u{275d}' | '\u{275e}'
            | '\u{301d}'..='\u{301f}' | '\u{ff02}'
    )
}

/// Steers the terminal, turns the order around, or shows nothing or a blank: control characters,
/// everything that Unicode calls default ignorable, and the blank Braille pattern.
fn is_unseen(one: char) -> bool {
    one.is_control()
        || matches!(
            one,
            '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
                | '\u{180b}'..='\u{180f}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}' | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffc}'
                | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

#[test]
fn a_foreign_text_is_one_quoted_line_of_visible_characters() {
    for (text, shown) in [
        ("Shout", "\"Shout\""),
        ("", "\"\""),
        (" \n a \t\r\n\u{a0}\u{3000}\u{2028} b  ", "\"a b\""),
        ("a \u{200b} \u{2800} b", "\"a b\""),
        (
            "a\" Id \u{201c}b\u{201d} \u{ab}c\u{ff02}",
            "\"a' Id 'b' 'c'\"",
        ),
        ("\u{1b}[2Ja\u{7f}\u{9b}", "\"[2Ja\""),
        (
            "\u{ad}\u{34f}\u{61c}\u{115f}\u{1160}\u{17b4}\u{17b5}\u{180e}",
            "\"\"",
        ),
        (
            "\u{2800}\u{3164}\u{ffa0}\u{fe00}\u{fe0f}\u{202e}\u{e0041}",
            "\"\"",
        ),
        (
            "\u{dc}n\u{ef}c\u{f6}d\u{e9} \u{1f980}",
            "\"\u{dc}n\u{ef}c\u{f6}d\u{e9} \u{1f980}\"",
        ),
        ("123456789", "\"12345678...\""),
    ] {
        assert_eq!(
            quoted(text, 8 + 6 * usize::from(!text.starts_with('1'))),
            shown
        );
    }
}
