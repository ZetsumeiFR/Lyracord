//! Where a link ends, given the markdown around it.

use super::{Bracket, Scanner, Token, dropped_at_end, is_space, is_word};

#[derive(Clone, Copy)]
pub(super) struct Word {
    end: usize,
    /// The end without what Discord drops.
    plain: usize,
    /// Another `://` comes before or after the scheme in the same word.
    several: bool,
}

struct LinkEnd {
    at: usize,
    certain: bool,
    /// Discord reads markdown inside, as it does for text but not for addresses.
    markdown: bool,
}

/// Markers that may open around a link, longest first, and how their partner is found.
const MARKERS: [&[u8]; 6] = [b"||", b"~~", b"**", b"__", b"*", b"_"];

impl Scanner<'_> {
    pub(super) fn link(&mut self) {
        let start = self.at;
        let shortest = start + self.scheme();
        let word = self.word(start, shortest);
        if word.several {
            // Nothing in this word is edited, and no later link starts in it.
            self.no_links_until = word.end;
            if self.bytes.get(word.end) == Some(&b'`') {
                self.glued = Some(word.end);
            }
            self.at = start + 1;
            return;
        }
        let end = match self.context_end(start, word) {
            Some(end) => end,
            None if self.bytes.get(word.end) == Some(&b'`') => {
                self.glued = Some(word.end);
                self.at = word.end;
                return;
            }
            None => LinkEnd {
                at: word.plain,
                certain: true,
                markdown: true,
            },
        };
        let (at, certain) = match end.markdown.then(|| self.first_closer(start, end.at)) {
            Some(Some(closer)) => (closer, false),
            Some(None) | None => (end.at, end.certain),
        };
        if at <= shortest {
            self.at = start + 1;
            return;
        }
        self.found.push(Token::Link {
            span: start..at,
            certain,
        });
        self.at = at;
        if let Bracket::Address(_) = self.bracket {
            self.bracket = Bracket::None;
        }
    }

    /// The word a link starting at `start` lies in, its scheme ending at `after_scheme`. Each
    /// word is read once: it holds one link at most, or none.
    fn word(&mut self, start: usize, after_scheme: usize) -> Word {
        let mut end = start;
        // Another address came earlier in the word, or this one continues it, as after `ftp://a/`.
        let mut several = self.address_in_word
            || start
                .checked_sub(1)
                .is_some_and(|before| b"/:".contains(&self.bytes[before]));
        for c in self.text[start..].chars() {
            self.work += 1;
            if is_space(c) || c == '<' || c == '`' {
                break;
            }
            several |= end >= after_scheme && self.bytes[end..].starts_with(b"://");
            end += c.len_utf8();
        }
        Word {
            end,
            plain: self.strip(start, end),
            several,
        }
    }

    /// `end` without the punctuation Discord drops at the end of a link.
    fn strip(&mut self, start: usize, mut end: usize) -> usize {
        while end > start && dropped_at_end(self.bytes[end - 1]) {
            end -= 1;
            self.work += 1;
        }
        end
    }

    /// Where markdown right before the link ends it, if it does.
    fn context_end(&mut self, start: usize, word: Word) -> Option<LinkEnd> {
        let opener = |length: usize| {
            start
                .checked_sub(length)
                .filter(|&at| at >= self.escaped_until)
        };
        if opener(1).is_some_and(|at| self.bytes[at] == b'<') {
            let at = self.find(start, word.end, |bytes, at| bytes[at] == b'>')?;
            return Some(LinkEnd {
                at,
                certain: true,
                markdown: false,
            });
        }
        if self.bracket == Bracket::Address(start) {
            // An address ends at the first `)`; a backslash makes Discord read it otherwise.
            let at = self.find(start, word.end, |bytes, at| b")\\".contains(&bytes[at]))?;
            let certain = self.bytes[at] == b')' && at == word.plain;
            return Some(LinkEnd {
                at,
                certain,
                markdown: false,
            });
        }
        if self.bracket == Bracket::Open {
            let close = self.find(start, word.end, |bytes, at| bytes[at] == b']')?;
            if self.bytes.get(close + 1) != Some(&b'(') {
                return None;
            }
            let at = self.strip(start, close);
            return Some(LinkEnd {
                at,
                certain: at == word.plain,
                markdown: true,
            });
        }
        for marker in MARKERS {
            let Some(at) = opener(marker.len()) else {
                continue;
            };
            if &self.bytes[at..start] != marker || !self.opens_here(at) {
                continue;
            }
            let close = self.find(start, word.end, |bytes, at| closes(bytes, at, marker))?;
            let at = self.strip(start, close);
            return Some(LinkEnd {
                at,
                certain: true,
                markdown: true,
            });
        }
        None
    }

    /// A marker at `at` opens when it starts the text, a word or another marker.
    fn opens_here(&self, at: usize) -> bool {
        self.text[..at]
            .chars()
            .next_back()
            .is_none_or(|before| is_space(before) || "|*~_".contains(before))
    }

    /// The first place in the link where markdown seen earlier may close.
    fn first_closer(&mut self, start: usize, end: usize) -> Option<usize> {
        let seen = &self.seen;
        let markers: Vec<&[u8]> = [
            (seen.pipes, b"||".as_slice()),
            (seen.tildes, b"~~"),
            (seen.stars, b"*"),
            (seen.underscores, b"_"),
        ]
        .into_iter()
        .filter_map(|(seen, marker)| seen.then_some(marker))
        .collect();
        if markers.is_empty() {
            return None;
        }
        self.find(start, end, |bytes, at| {
            markers.iter().any(|marker| closes(bytes, at, marker))
        })
    }

    fn find(
        &mut self,
        from: usize,
        to: usize,
        found: impl Fn(&[u8], usize) -> bool,
    ) -> Option<usize> {
        for at in from..to {
            self.work += 1;
            if found(self.bytes, at) {
                return Some(at);
            }
        }
        None
    }
}

/// Whether `marker` at `at` can close what it opened, as Discord's rules for each say.
fn closes(bytes: &[u8], at: usize, marker: &[u8]) -> bool {
    if !bytes[at..].starts_with(marker) {
        return false;
    }
    let after = bytes.get(at + marker.len()).copied();
    match marker {
        b"_" => after.is_none_or(|byte| !is_word(byte)),
        b"__" => after != Some(b'_'),
        b"*" | b"**" => after != Some(b'*'),
        _ => true,
    }
}
