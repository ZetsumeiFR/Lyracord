//! Lines for a terminal. A terminal goes on with a long line in its first column, where Lyracord's own
//! lines start. So a line with a text of a plugin is broken here, and what follows is marked: whatever is
//! not indented was written by Lyracord.
//!
//! Only an id stands in our own sentences as it is. It has lowercase letters, digits and hyphens, and
//! whoever reads it there has typed it.

use std::io::{stderr, stdin, stdout};
use std::os::fd::AsFd;

use rustix::termios::tcgetwinsize;

/// Without a terminal, and the most in a wide one: longer lines are hard to read.
const WIDEST: usize = 80;
/// Labels and marks need this much. The question is not asked in a narrower terminal.
pub const NARROWEST: usize = 20;

/// Of the terminal. The output of `lyracord plugin list | less` has none, but the input has.
pub fn columns() -> Option<usize> {
    let (input, output, errors) = (stdin(), stdout(), stderr());
    [output.as_fd(), errors.as_fd(), input.as_fd()]
        .into_iter()
        .filter_map(|one| tcgetwinsize(one).ok())
        .map(|size| usize::from(size.ws_col))
        .find(|columns| *columns > 0)
}

/// A line with a text of a plugin, which the caller has quoted. `start` holds at least two blanks and
/// the label.
pub fn foreign(start: &str, text: &str) -> String {
    let rest = format!("{:<1$}", "  |", start.len().max(4));
    broken(start, &rest, text)
}

/// A line of our own.
pub fn own(start: &str, text: &str) -> String {
    broken(start, &" ".repeat(start.len()), text)
}

fn broken(start: &str, rest: &str, text: &str) -> String {
    let columns = columns().unwrap_or(WIDEST).clamp(NARROWEST, WIDEST);
    // Everything beyond ASCII counts as wide, which breaks some lines early and none late.
    let width = |one: char| if one.is_ascii() { 1 } else { 2 };
    let mut lines = start.to_owned();
    let (mut used, mut is_new) = (start.len(), true);
    for word in text.split(' ') {
        let needed: usize = word.chars().map(width).sum();
        if !is_new && used + 1 + needed <= columns {
            lines.push(' ');
            used += 1;
        } else if !is_new {
            lines = lines + "\n" + rest;
            used = rest.len();
        }
        for one in word.chars() {
            if used + width(one) > columns {
                lines = lines + "\n" + rest;
                used = rest.len();
            }
            lines.push(one);
            used += width(one);
        }
        is_new = false;
    }
    lines.push('\n');
    lines
}
