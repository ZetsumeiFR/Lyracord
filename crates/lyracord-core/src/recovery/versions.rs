use std::fmt;

use serde::{Deserialize, Serialize};

/// How many versions are remembered. Far more than can take turns.
pub(super) const KNOWN_VERSIONS: usize = 16;

/// What was running. A new version is a new chance for everything that was off.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Versions {
    pub phoenix: String,
    pub lyracord: String,
}

impl Versions {
    /// A build of the client by its version and the hash of its package, with this Lyracord.
    pub fn new(phoenix: &impl fmt::Display, package: &impl fmt::Display) -> Self {
        Self {
            phoenix: format!("{phoenix} {package}"),
            lyracord: env!("CARGO_PKG_VERSION").to_owned(),
        }
    }
}
