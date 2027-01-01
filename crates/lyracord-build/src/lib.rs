//! Which build of Lyracord this is. The program and the library have to come from the same one: they share files
//! whose meaning they must agree on, and during development many builds have the same version.

mod hash;

pub use hash::hash;

/// How the mark begins.
pub const PREFIX: &str = "lyracord-build:";

/// Stands in the library as it is, where the launcher looks for it: the version, and a hash of all sources.
pub const MARK: &str = concat!(
    "lyracord-build:",
    env!("CARGO_PKG_VERSION"),
    "+",
    env!("LYRACORD_SOURCES"),
    ";"
);
