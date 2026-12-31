//! JSON objects as ordered members whose names and values stay the text they were written as.
//!
//! Only the syntax is checked here, by serde_json's skipping of ignored values. That neither
//! recurses nor gives any name a meaning, which its `Value` and `RawValue` do.

use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::{Deserializer, Value};

const WHITESPACE: [char; 4] = [' ', '\t', '\n', '\r'];

/// One name and value of an object, both as JSON text.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Member {
    pub(super) name: String,
    pub(super) value: String,
}

impl Member {
    pub(super) fn new(name: &str, value: impl Into<Value>) -> Self {
        Self {
            name: text(name),
            value: text(value),
        }
    }

    pub(super) fn is_named(&self, name: &str) -> bool {
        decoded(&self.name).is_some_and(|own| own == name)
    }
}

/// The text of a value this version writes.
pub(super) fn text(value: impl Into<Value>) -> String {
    value.into().to_string()
}

/// What a JSON string says. `None` for text that is no string, or no valid Unicode.
pub(super) fn decoded(string: &str) -> Option<String> {
    serde_json::from_str(string).ok()
}

/// # Errors
/// When the text is not exactly one JSON value. The error tells the line and column.
pub(super) fn check_syntax(text: &str) -> serde_json::Result<()> {
    serde_json::from_str::<IgnoredAny>(text).map(drop)
}

/// The members of an object in the order they were written, repetitions included. `None` when
/// the text, whose syntax was checked, is another kind of value.
pub(super) fn members(object: &str) -> Option<Vec<Member>> {
    let mut rest = object.trim_matches(WHITESPACE).strip_prefix('{')?;
    let mut members = Vec::new();
    loop {
        rest = rest.trim_start_matches(WHITESPACE);
        if rest.starts_with('}') {
            return Some(members);
        }
        let (name, after) = first_value(rest)?;
        let after = after.trim_start_matches(WHITESPACE).strip_prefix(':')?;
        let (value, after) = first_value(after)?;
        members.push(Member {
            name: name.to_owned(),
            value: value.to_owned(),
        });
        let after = after.trim_start_matches(WHITESPACE);
        rest = after.strip_prefix(',').unwrap_or(after);
    }
}

/// Splits the text behind its first value.
fn first_value(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches(WHITESPACE);
    let mut values = Deserializer::from_str(text).into_iter::<IgnoredAny>();
    values.next()?.ok()?;
    text.split_at_checked(values.byte_offset())
}

/// The text of an object that stands `depth` levels deep.
pub(super) fn object(depth: usize, members: &[Member]) -> String {
    if members.is_empty() {
        return "{}".to_owned();
    }
    let outer = "  ".repeat(depth);
    let lines: Vec<String> = members
        .iter()
        .map(|Member { name, value }| format!("{outer}  {name}: {value}"))
        .collect();
    format!("{{\n{}\n{outer}}}", lines.join(",\n"))
}

/// The members of one object while the known ones are taken out. Every problem is a sentence
/// for the damage report; it names no value.
pub(super) struct Fields {
    place: String,
    members: Vec<Member>,
}

impl Fields {
    pub(super) fn read(place: String, object: &str) -> Result<Self, String> {
        match members(object) {
            Some(members) => Ok(Self { place, members }),
            None => Err(format!("{place} is not an object")),
        }
    }

    /// The text of a known field. It may be left out, but not appear twice.
    pub(super) fn take_text(&mut self, name: &str) -> Result<Option<String>, String> {
        let is_field = |member: &Member| member.is_named(name);
        let Some(first) = self.members.iter().position(is_field) else {
            return Ok(None);
        };
        let value = self.members.remove(first).value;
        if self.members.iter().any(is_field) {
            return Err(format!("{name} appears twice in {}", self.place));
        }
        Ok(Some(value))
    }

    pub(super) fn take<T: DeserializeOwned>(
        &mut self,
        name: &str,
        expected: &str,
    ) -> Result<Option<T>, String> {
        self.take_text(name)?
            .map(|value| serde_json::from_str(&value))
            .transpose()
            .map_err(|_| format!("{name} in {} is not {expected}", self.place))
    }

    /// What was not taken.
    pub(super) fn into_unknown(self) -> Vec<Member> {
        self.members
    }
}
