use std::collections::HashSet;
use std::hash::Hash;

use serde::{Deserialize, Serialize};

/// Whether a site can be used in an image.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Resolution {
    /// Every anchor has exactly one candidate, and the search found no way into a function to hook but its
    /// entry. This is no promise that the hook engine accepts the function: it checks the instructions
    /// at the entry and the jumps inside the function itself, and can still refuse it.
    Ready,
    /// Nothing fits the anchor.
    Missing { anchor: String },
    /// Several candidates fit one anchor. None of them is used.
    Ambiguous { count: usize },
    /// The place was found, but is not what Lyracord knows how to use.
    Incompatible { reason: String },
}

/// Why a locator stopped: any [`Resolution`] but `Ready`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Unresolved {
    pub(crate) resolution: Resolution,
    /// The anchor that failed, also where the resolution does not hold it.
    pub(crate) anchor: Option<String>,
}

impl Unresolved {
    pub fn missing(anchor: &str) -> Self {
        Self {
            resolution: Resolution::Missing {
                anchor: anchor.to_owned(),
            },
            anchor: Some(anchor.to_owned()),
        }
    }

    pub fn ambiguous(anchor: &str, count: usize) -> Self {
        Self {
            resolution: Resolution::Ambiguous { count },
            anchor: Some(anchor.to_owned()),
        }
    }

    pub fn incompatible(reason: impl Into<String>) -> Self {
        Self {
            resolution: Resolution::Incompatible {
                reason: reason.into(),
            },
            anchor: None,
        }
    }
}

/// The only candidate for an anchor. The same candidate found several times counts once.
///
/// # Errors
/// `Missing` without a candidate, `Ambiguous` with several.
pub fn exactly_one<T: Eq + Hash>(
    anchor: &str,
    candidates: impl IntoIterator<Item = T>,
) -> Result<T, Unresolved> {
    let candidates: HashSet<T> = candidates.into_iter().collect();
    let count = candidates.len();
    match (count, candidates.into_iter().next()) {
        (1, Some(only)) => Ok(only),
        (0, _) | (_, None) => Err(Unresolved::missing(anchor)),
        (_, Some(_)) => Err(Unresolved::ambiguous(anchor, count)),
    }
}
