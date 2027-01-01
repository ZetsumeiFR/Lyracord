//! The library in a stand-in client: a small program in the place of Phoenix in a temporary store.
//! See `examples/stand-in-phoenix` and `examples/stand-in-loader`.

#![cfg(target_os = "linux")]

mod children;
mod files;
mod recovery;
mod runtime;
mod start;
mod support;
mod third_party;
