//! What the user chose, kept in one JSON file that the command line and the loader share.
//!
//! The file says what is wanted. Whether a plugin really runs is the engine's to know, and is
//! never written here.
//!
//! What always holds:
//!
//! 1. A reader finds a complete old file or a complete new one, whenever a save stops.
//! 2. A save changes what is on disk at that moment, under a lock, one choice at a time. No
//!    copy of the settings can take the place of the current ones.
//! 3. A permission exists only because of a grant that no later save took back. When that is
//!    unsure, because the backup had to be used, no permission is left.
//! 4. Nothing damaged or newer is overwritten unasked: damage is reported and kept aside,
//!    a newer schema is only read, and an error before the last rename leaves the file alone.
//! 5. What this version does not know keeps its text, its order and its repetitions; only the
//!    space between entries is laid out anew, and known fields come first. No name inside an
//!    unknown value has a meaning, and no depth of nesting exhausts the stack.
//! 6. A name this version uses must appear once; which of two counts is never guessed. Twice in
//!    the file, in `plugins` or in a plugin is damage. A setting is known only to its manifest,
//!    so there it is an error of that setting alone, until a new value is chosen.

mod document;
mod edit;
mod error;
mod files;
mod json;
mod store;
#[cfg(test)]
mod tests;

pub use document::Settings;
pub use edit::SettingsEdit;
pub use error::{FileProblem, Recovery, SettingsError};
pub use store::{Loaded, Revision, SettingsStore};
