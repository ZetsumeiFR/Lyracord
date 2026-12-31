//! Fetches, verifies and stores official Phoenix builds.
//!
//! [`Store::fetch`] is the only operation that uses the network, and it reaches Discord's update
//! hosts only. Everything a caller can read from a [`Store`] was verified before it got there.

#![cfg_attr(
    test,
    allow(clippy::disallowed_methods, reason = "tests damage stores on purpose")
)]

mod archive;
mod build;
mod checkpoint;
mod error;
mod journal;
mod ledger;
mod manifest;
mod notice;
mod ownership;
mod recovery;
mod source;
mod state;
mod store;
#[cfg(test)]
mod test_support;
mod unpack;
mod workspace;

pub use build::Build;
pub use error::Error;
pub use manifest::{Platform, Sha256, Version};
pub use notice::Notice;
pub use store::{Fetched, OldBuilds, Selection, Store};
