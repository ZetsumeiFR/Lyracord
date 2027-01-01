//! What the sites need of the running client: its memory, the thread of its interface, and a new frame.
//!
//! The functions behind it are found anew in each build, by `lyracord_locate::SHARED`. Where one is not
//! found, the calls that need it return an error and everything else works. `docs/sites/shared.md` says how each
//! signature was proven. The rules:
//!
//! - **Memory.** What the client frees has to come from its allocator, and what it gives away has to go back
//!   there, with the size and alignment it was made with; see [`Block`]. Any thread may do that at any time.
//! - **Interface thread.** [`post`] and [`run`] are for any thread. Work runs between two events of the
//!   client, in the order it was posted, never while the client handles an event. It has to be short,
//!   because the client does not draw meanwhile.
//! - **Frames.** [`request_frame`] is for any thread too.
//! - **Panics.** One in the work given to the interface thread is caught and counted like every other of
//!   Lyracord's. It ends that work and nothing else.
//!
//! Before the client has made its dispatcher, [`post`] says [`NotRun::TooEarly`]. Between that and its first
//! event, work waits. Once the process ends, nothing new is taken, and what still waits is dropped unrun.

mod frame;
mod memory;
pub(crate) mod self_test;
#[cfg(target_os = "linux")]
mod task;
#[cfg(test)]
mod tests;
mod thread;

use lyracord_locate::{SharedId, Subject};

use crate::plan::{Entry, State};
use crate::{Located, Refusal};

pub use frame::{Frame, request_frame};
pub use memory::{Block, NoMemory};
pub use thread::{NotRun, is_interface_thread, post, run};

/// Takes what was found into use. Two of the three are hooks.
///
/// # Safety
/// Only in the constructor of the library, while no other thread exists, and with what the locator of this
/// name found.
pub(crate) unsafe fn install(id: SharedId, located: &Located) -> Result<(), Refusal> {
    // SAFETY: passed on.
    unsafe {
        match id {
            SharedId::Allocator => memory::install(located),
            SharedId::InterfaceThread => thread::install(located),
            SharedId::Frame => frame::install(located),
        }
    }
}

/// A line for the log about each thing that this start does without.
pub(crate) fn left_out(shared: &[Entry<SharedId>]) -> impl Iterator<Item = String> {
    let absent = shared.iter().filter(|entry| entry.state != State::Active);
    absent.map(|entry| {
        let reason = entry.reason.as_deref().unwrap_or_default();
        format!("{} is not there: {reason}", entry.site.name())
    })
}
