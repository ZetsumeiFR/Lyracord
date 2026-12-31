//! Where the code and the links of a message are, read the way Discord shows it, in one forward
//! pass that decides both together. Every byte is looked at a bounded number of times.
//!
//! When two readings are possible, the scan takes the one that protects more:
//!
//! - Backticks open code. A run of three opens a block that ends at the next three after at
//!   least one character; a longer run ends only at a later run at least as long; otherwise code ends at the next run of the same length, or
//!   at a shorter one when Discord drops opening backticks one by one. Code that nothing closes
//!   protects the rest of the message.
//! - A link starts at `http://` or `https://` and runs to the next space, `<` or backtick.
//!   Discord leaves the punctuation in [`dropped_at_end`] out of its end. Markdown just before
//!   it (`<`, `](`, `[`, `||`, `~~`, `**`, `__`, `*`, `_`) ends it at its partner instead.
//! - A link glued to a backtick is no link: Discord may read the backticks as part of it.
//! - A word with a second `://`, of any scheme and before or after, holds no link: nothing tells where one address ends and the
//!   next begins, so one host must never judge the other's fields. An address encoded in a
//!   query value has no `://` and is no reason to stop.
//! - Where the end of a link is unclear, because the two readings above differ or markdown seen
//!   earlier may close inside it, the link says so. What follows its end is not touched.

mod code;
mod link;

use std::ops::Range;

use code::Runs;

pub(crate) enum Token {
    /// Code, backticks included. `plain`: a single backtick on each side, closed, and nothing
    /// around it that could make Discord read it otherwise.
    Code { span: Range<usize>, plain: bool },
    /// A link outside code. `certain`: its last byte surely ends the link.
    Link { span: Range<usize>, certain: bool },
}

/// Put `text` in the place of `range`.
pub(crate) struct Edit {
    pub range: Range<usize>,
    pub text: String,
}

/// The message with the edits, which come in order and do not overlap. `None` without edits.
pub(crate) fn apply(text: &str, edits: &[Edit]) -> Option<String> {
    if edits.is_empty() {
        return None;
    }
    let mut new = String::with_capacity(text.len());
    let mut copied = 0;
    for edit in edits {
        new.push_str(&text[copied..edit.range.start]);
        new.push_str(&edit.text);
        copied = edit.range.end;
    }
    new.push_str(&text[copied..]);
    Some(new)
}

pub(crate) fn tokens(text: &str) -> Vec<Token> {
    Scanner::new(text).run().0
}

/// Discord leaves these out at the end of a link.
pub(crate) fn dropped_at_end(byte: u8) -> bool {
    b".,:;\"')]".contains(&byte)
}

/// What separates words for Discord: JavaScript's `\s`.
fn is_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bracket {
    None,
    /// A `[` that may open the text of a masked link.
    Open,
    /// The address of a masked link may start here, right after `](`.
    Address(usize),
}

/// Markdown seen in the text so far that may close inside a later link.
#[derive(Default)]
struct Seen {
    pipes: bool,
    tildes: bool,
    stars: bool,
    underscores: bool,
}

struct Scanner<'a> {
    text: &'a str,
    bytes: &'a [u8],
    at: usize,
    found: Vec<Token>,
    runs: Runs,
    bracket: Bracket,
    seen: Seen,
    /// The end of the last escape such as `\*`; what lies before it opens nothing.
    escaped_until: usize,
    /// No link starts before this: the word it ends holds two addresses.
    no_links_until: usize,
    /// A `://` of any scheme came earlier in the current word.
    address_in_word: bool,
    /// Where the last link glued to a backtick stopped.
    glued: Option<usize>,
    work: usize,
}

impl<'a> Scanner<'a> {
    fn new(text: &'a str) -> Self {
        let mut work = 0;
        let runs = Runs::new(text.as_bytes(), &mut work);
        Self {
            text,
            bytes: text.as_bytes(),
            at: 0,
            found: Vec::new(),
            runs,
            bracket: Bracket::None,
            seen: Seen::default(),
            escaped_until: 0,
            no_links_until: 0,
            address_in_word: false,
            glued: None,
            work,
        }
    }

    /// The tokens and how many steps finding them took.
    fn run(mut self) -> (Vec<Token>, usize) {
        while let Some(&byte) = self.bytes.get(self.at) {
            self.work += 1;
            let next = self.bytes.get(self.at + 1).copied();
            match byte {
                b'\\' if next.is_some_and(|next| next.is_ascii_punctuation()) => {
                    self.at += 2;
                    self.escaped_until = self.at;
                }
                b'`' => self.code(),
                b'h' | b'H' if self.at >= self.no_links_until && self.scheme() > 0 => self.link(),
                _ => {
                    self.note_word(byte);
                    self.plain(byte, next);
                    self.at += 1;
                }
            }
        }
        (self.found, self.work)
    }

    fn plain(&mut self, byte: u8, next: Option<u8>) {
        match byte {
            b'[' => self.bracket = Bracket::Open,
            b']' => {
                self.bracket = if self.bracket == Bracket::Open && next == Some(b'(') {
                    Bracket::Address(self.at + 2)
                } else {
                    Bracket::None
                };
            }
            b'|' if next == Some(b'|') => self.seen.pipes = true,
            b'~' if next == Some(b'~') => self.seen.tildes = true,
            b'*' => self.seen.stars = true,
            b'_' => {
                let after_word = self
                    .at
                    .checked_sub(1)
                    .is_some_and(|before| is_word(self.bytes[before]));
                if next == Some(b'_') || !after_word {
                    self.seen.underscores = true;
                }
            }
            _ => {}
        }
    }

    /// Keeps [`Scanner::address_in_word`] up to date for a byte read as text.
    fn note_word(&mut self, byte: u8) {
        if byte == b':' && self.bytes[self.at..].starts_with(b"://") {
            self.address_in_word = true;
        } else if byte == b'<'
            || self
                .text
                .get(self.at..)
                .and_then(|rest| rest.chars().next())
                .is_some_and(is_space)
        {
            self.address_in_word = false;
        }
    }

    fn code(&mut self) {
        self.address_in_word = false;
        let start = self.at;
        let close = self.runs.code_end(self.bytes, start, &mut self.work);
        let plain = close.single && self.glued != Some(start) && self.bracket != Bracket::Open;
        self.found.push(Token::Code {
            span: start..close.end,
            plain,
        });
        self.at = close.end;
    }

    /// The length of `http://` or `https://` here, in any case, or 0.
    fn scheme(&self) -> usize {
        let rest = &self.bytes[self.at..];
        [b"https://".as_slice(), b"http://"]
            .into_iter()
            .find(|scheme| {
                rest.get(..scheme.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
            })
            .map_or(0, <[u8]>::len)
    }
}

#[cfg(test)]
mod tests;
