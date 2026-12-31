//! Write Lyracord plugins in ordinary Rust.
//!
//! A plugin is a type with the trait [`Plugin`] and the attribute [`export`] above the `impl`:
//!
//! ```
//! use lyracord_sdk::{MessageSend, Plugin, Verdict, export};
//!
//! #[derive(Default)]
//! struct Shout;
//!
//! #[export]
//! impl Plugin for Shout {
//!     fn message_send(&mut self, message: &MessageSend) -> Verdict<String> {
//!         Verdict::Replace(message.text.to_uppercase())
//!     }
//! }
//! ```
//!
//! `docs/plugins.md` in the Lyracord repository is the guide, from `lyracord plugin new` to a
//! passing `lyracord plugin check`.

// The generated code names this crate by the path that plugins use.
#[cfg(target_arch = "wasm32")]
extern crate self as lyracord_sdk;

mod host;
mod plugin;
#[cfg(target_arch = "wasm32")]
mod runtime;

pub use host::{SettingType, StorageError, log, settings, storage};
pub use lyracord_api::{ChannelId, MessageKind, MessageSend, Typing, UploadName, Verdict};
/// Makes the plugin the one of this crate. Goes above `impl Plugin for …`.
///
/// It puts `plugin.toml` into the component and refuses to compile when an event method lacks
/// its permission there. Without it, the crate compiles but exports nothing.
pub use lyracord_sdk_macros::export;
pub use plugin::Plugin;

/// For the code that [`export`] writes, not for plugins.
#[doc(hidden)]
#[cfg(target_arch = "wasm32")]
pub mod __private {
    pub use crate::runtime::{Component, State, bindings, export_component};
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/plugins.md")]
struct Guide;
