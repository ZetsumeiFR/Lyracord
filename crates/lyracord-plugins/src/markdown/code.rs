//! Where the code that backticks open ends, following Discord's rules for code blocks and
//! inline code, and protecting the longer span where another reading is possible.

use std::ops::Range;

/// Every run of backticks in a message, with what each search needs precomputed, so that
/// finding an end costs no more than the text it skips.
pub(super) struct Runs {
    spans: Vec<Range<usize>>,
    /// `next[k][i]`: the first run from index `i` on whose length is `k + 1`, or at least 3 for
    /// `k = 2`. `spans.len()` when there is none.
    next: [Vec<usize>; 3],
    /// The run that holds or follows the last opener; openers only move forward.
    current: usize,
}

pub(super) struct CodeEnd {
    pub end: usize,
    /// One backtick opened it and one closed it, so it is inline code Discord surely shows.
    pub single: bool,
}

impl Runs {
    pub(super) fn new(bytes: &[u8], work: &mut usize) -> Self {
        let mut spans: Vec<Range<usize>> = Vec::new();
        for (at, _) in bytes.iter().enumerate().filter(|(_, byte)| **byte == b'`') {
            match spans.last_mut() {
                Some(run) if run.end == at => run.end += 1,
                _ => spans.push(at..at + 1),
            }
        }
        *work += bytes.len();
        let count = spans.len();
        let mut next = [
            vec![count; count + 1],
            vec![count; count + 1],
            vec![count; count + 1],
        ];
        for index in (0..count).rev() {
            for list in &mut next {
                list[index] = list[index + 1];
            }
            let class = spans[index].len().min(3) - 1;
            next[class][index] = index;
        }
        *work += count;
        Self {
            spans,
            next,
            current: 0,
        }
    }

    /// The end of the code that the backticks from `start` to the end of their run open. Code
    /// that nothing closes runs to the end of the message.
    pub(super) fn code_end(&mut self, bytes: &[u8], start: usize, work: &mut usize) -> CodeEnd {
        while self.spans[self.current].end <= start {
            self.current += 1;
            *work += 1;
        }
        let run = self.current;
        let ticks = self.spans[run].end - start;
        if ticks > 3 {
            return CodeEnd {
                end: self.long_fence_end(run, ticks, bytes.len(), work),
                single: false,
            };
        }
        let mut no_triple_from = bytes.len();
        if ticks == 3 {
            match self.block_end(bytes, start, run, work) {
                Ok(end) => return CodeEnd { end, single: false },
                Err(from) => no_triple_from = from,
            }
        }
        // Inline code ends at the next run exactly as long as its opener. Without one, Discord
        // reads the opening backticks one by one as text until a shorter run matches.
        let after = run + 1;
        let long = self.next[2][after];
        if let Some(close) = self.spans.get(long)
            && close.start < no_triple_from
            && close.len() <= ticks
        {
            return CodeEnd {
                end: close.end,
                single: false,
            };
        }
        for length in [2, 1] {
            if length <= ticks
                && let Some(close) = self.spans.get(self.next[length - 1][after])
            {
                return CodeEnd {
                    end: close.end,
                    single: ticks == 1,
                };
            }
        }
        CodeEnd {
            end: bytes.len(),
            single: false,
        }
    }

    /// A fence of more than three backticks. Discord may close it at the next three, even inside
    /// the opener, while other readers wait for a run at least as long. Protecting the longer of
    /// the two, it ends with the first later run of `ticks` or more, or with the message. The
    /// runs skipped lie inside that code, so no later call steps over them again.
    fn long_fence_end(&self, run: usize, ticks: usize, end: usize, work: &mut usize) -> usize {
        self.spans[run + 1..]
            .iter()
            .inspect(|_| *work += 1)
            .find(|span| span.len() >= ticks)
            .map_or(end, |span| span.end)
    }

    /// A code block: three backticks, an optional language line, then at least one character
    /// before the next three backticks. `Err` gives the position from which no three follow.
    fn block_end(
        &self,
        bytes: &[u8],
        start: usize,
        run: usize,
        work: &mut usize,
    ) -> Result<usize, usize> {
        let open = start + 3;
        if let Some(newline) = language_line(bytes, open, work) {
            let body = skip_newlines(bytes, newline + 1, work);
            if body < bytes.len()
                && let Some(at) = self.triple_from(run, body + 1, work)
            {
                return Ok(at + 3);
            }
        }
        let body = skip_newlines(bytes, open, work);
        if body < bytes.len()
            && let Some(at) = self.triple_from(run, body + 1, work)
        {
            return Ok(at + 3);
        }
        Err(body + 1)
    }

    /// The first position from `from` on where three backticks start.
    fn triple_from(&self, run: usize, from: usize, work: &mut usize) -> Option<usize> {
        // Between an opener and `from` lie only a language line and newlines, so this loop
        // steps over at most two runs.
        let mut index = run;
        while self.spans.get(index).is_some_and(|span| span.end <= from) {
            index += 1;
            *work += 1;
        }
        if let Some(span) = self.spans.get(index)
            && span.start < from
        {
            if span.end - from >= 3 {
                return Some(from);
            }
            index += 1;
        }
        self.spans.get(self.next[2][index]).map(|span| span.start)
    }
}

/// The newline after a language name such as `rust` or `c++` that starts at `from`.
fn language_line(bytes: &[u8], from: usize, work: &mut usize) -> Option<usize> {
    let length = bytes[from..]
        .iter()
        .take_while(|byte| byte.is_ascii_alphanumeric() || b"_+-.#".contains(byte))
        .count();
    *work += length;
    (length > 0 && bytes.get(from + length) == Some(&b'\n')).then_some(from + length)
}

fn skip_newlines(bytes: &[u8], from: usize, work: &mut usize) -> usize {
    let count = bytes.get(from..).map_or(0, |rest| {
        rest.iter().take_while(|byte| **byte == b'\n').count()
    });
    *work += count;
    from + count
}
