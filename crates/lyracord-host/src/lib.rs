//! Runs Lyracord inside the Phoenix process.
//!
//! [`enter`] is called by the library's constructor. Its rules:
//!
//! 1. It does nothing at all in any program but the managed client; see `client`.
//! 2. It does not hide. The client's environment stays as it was started with, and the library stays in the
//!    client's memory map under its own name, so the client's own reports tell about it. Programs outside the
//!    client's package get an environment without the library; see `children`. On macOS no environment names it: the
//!    guard of the client's copy loads it, see `lyracord-guard-library`.
//! 3. Everything that needs the client's code happens in the constructor, while it is the only
//!    thread: write the marker, read the image, find the sites and what they share, make the plan,
//!    drop the image, install the hooks. Whatever may block, such as plugins, settings, status and log,
//!    runs afterwards on threads of Lyracord's own; see `service`.
//! 4. A fault of Lyracord never leaves the user without a client. Before each step that could break
//!    it, the marker says which one it is; [`lyracord_core::recovery`] has the rules for the next
//!    start. Whatever cannot be done safely is left out, with a reason in `status.json`.
//! 5. A panic is caught where Lyracord's code begins, in the constructor, in each thread and in each
//!    [`Gate`], and its message is never shown or stored, because it can hold message text.
//!
//! These still end the client, and the marker is what helps then: a crash in a hooked function or in
//! unsafe code, a stack overflow, no memory left, a panic while another one unwinds, a panic outside
//! a [`Gate`] in a detour, and an original that unwinds through its detour.
//!
//! # What sites share
//!
//! [`runtime`] gives them the client's memory, its interface thread and its frames.
//!
//! # Adding a site
//!
//! Fill in the site's own module in `sites` and its locator in `lyracord-locate`; nothing else
//! lists sites. See [`HostSite`].

#![allow(unsafe_code)]

#[cfg(not(panic = "unwind"))]
compile_error!("a panic of Lyracord must never end the client, so it has to unwind");

mod boot;
#[cfg(target_os = "linux")]
mod children;
mod client;
mod contain;
mod ending;
mod gate;
mod health;
mod log;
#[cfg(target_os = "macos")]
mod macos;
mod marker;
mod plan;
mod probe;
mod replace;
pub mod runtime;
mod service;
mod signals;
mod site;
mod sites;
mod status;
mod third_party;

pub use boot::{Options, enter};
#[cfg(target_os = "linux")]
pub use ending::exit_at_once;
pub use gate::{Gate, Step};
pub use lyracord_locate::{SharedId, Subject};
pub use probe::{NoProbe, Point, Probe};
pub use service::engine;
pub use site::{HostSite, Located, Refusal};
pub use sites::SITES;

/// For [`replace_system_functions`] only.
#[cfg(target_os = "linux")]
#[doc(hidden)]
pub mod replaced {
    pub use libc::{posix_spawn_file_actions_t, posix_spawnattr_t};

    pub use crate::children::{execvp, spawn};
}
