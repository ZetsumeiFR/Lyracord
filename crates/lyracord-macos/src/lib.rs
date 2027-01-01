//! The copy of the official client that Lyracord starts on macOS.
//!
//! macOS knows a program by its identifier and its signature. Started as it comes, a second client would be the regular
//! Discord to macOS: with its links, its permissions and its groups in the keychain. So Lyracord makes a copy of a
//! verified build, gives it an identity of its own, puts the guard in and signs it on this computer. The build in the
//! store stays as it came, and the regular Discord is neither read nor changed.
//!
//! ```text
//! <data>/client/Lyracord Phoenix.app   the copy
//! <data>/client/copy.json              what it is made of, see [`lyracord_core::copy`]
//! <data>/client/library                a link to Lyracord's library, while it is wanted
//! <data>/client.new/                   a copy that is being made, or an old one that is being removed
//! <data>/home, <data>/discord          the copy's home and data folder
//! ```
//!
//! The signature covers everything in the bundle, and macOS ties permissions to it. So whatever changes more often than
//! the client stays outside: Lyracord's library and its compile helper, which belong together.

mod contents;
mod copy;
mod dress;
mod error;
mod identity;
mod program;
#[cfg(target_os = "macos")]
mod running;
mod tools;

pub use copy::{Copies, Copy, Source};
pub use error::CopyError;
pub use identity::{DISCORD, OWN as IDENTIFIER, Original};
pub use program::ProgramError;
#[cfg(target_os = "macos")]
pub use running::{Watch, open, program, running, show_notice};
pub use tools::{Apple, ToolError, Tools};
