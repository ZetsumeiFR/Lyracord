use std::fmt::Debug;

use lyracord_api::SiteId;
use serde::{Deserialize, Serialize};

mod sealed {
    pub trait Sealed {}
    impl Sealed for lyracord_api::SiteId {}
    impl Sealed for super::SharedId {}
}

/// What a locator looks for: a site, or something that several sites need.
pub trait Subject: Copy + Eq + Debug + sealed::Sealed + 'static {
    /// Ends the name of the cache file, so that one kind never replaces the answers of the other.
    const SUFFIX: &'static str;
    /// Whether the cache also keeps that something was not found. It cannot be checked against the
    /// image like a place, only that the build and the rules of the search are the same.
    const KEEPS_FAILURES: bool;

    /// The stable name used in files and shown to users.
    fn name(self) -> &'static str;
}

impl Subject for SiteId {
    const SUFFIX: &'static str = "";
    const KEEPS_FAILURES: bool = false;

    fn name(self) -> &'static str {
        self.as_str()
    }
}

/// What several sites need of the running client. None of them is a site: no plugin asks for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SharedId {
    /// The functions with which the client gets memory and gives it back.
    Allocator,
    /// The way of work to the thread of the interface.
    InterfaceThread,
    /// The way to have everything drawn again.
    Frame,
}

impl Subject for SharedId {
    const SUFFIX: &'static str = "-shared";
    const KEEPS_FAILURES: bool = true;

    fn name(self) -> &'static str {
        match self {
            Self::Allocator => "allocator",
            Self::InterfaceThread => "interface-thread",
            Self::Frame => "frame",
        }
    }
}
