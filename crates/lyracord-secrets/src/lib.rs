//! A sign-in of Lyracord's own on Linux.
//!
//! The client names its records in the desktop keyring by the account, so a copy of it would use the
//! records of a regular Discord. [`Proxy`] stands between the copy and the session bus: it passes
//! everything on as it is, except that the client's records get a name of their own in messages to
//! and from the secret service. The client never sees that name, and cannot reach a record that has
//! another one. Of the bus itself it may not ask what would bring it the messages of others.
//!
//! All of that is proven with gnome-keyring, so the client reaches no other secret service. [`keyring`]
//! tells which one there is.
#![cfg(target_os = "linux")]

mod address;
mod bus;
mod ends;
mod handshake;
mod keyring;
mod lane;
mod message;
mod proxy;
mod refusal;
mod relay;
mod stream;
mod values;

pub use address::session_bus;
pub use proxy::{Keyring, Proxy, StartError, keyring};
