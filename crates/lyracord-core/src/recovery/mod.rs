//! What Lyracord remembers about how the client ended, and what it leaves out because of that.
//!
//! This is the one place that decides it. The loader keeps the marker of the running client, the
//! command line writes down how the client ended, and both ask [`State::settle`].
//!
//! # The marker
//!
//! One [`Run`] exists while a client with Lyracord runs, and until its end was settled:
//!
//! ```text
//!   begin            constructor done     30 s with a running event loop
//!  -------> Loading ----------------> Starting -----------------------> Healthy
//! ```
//!
//! At any stage it names the sites that are being installed or are in their first call.
//! How the run ended is known in one of three ways: the library notes the exit from inside, the launcher
//! notes the exit code or the signal, or nobody did and only the marker is left.
//!
//! # What an end means
//!
//! | End | While a site is named | Loading or Starting | Healthy |
//! | --- | --- | --- | --- |
//! | exit code 0 | clean | clean | clean |
//! | crash signal, other exit code | the site | failed start | crash |
//! | killed, or nobody knows | the site | failed start | nothing |
//! | nobody knows, and the computer restarted since | nothing | nothing | nothing |
//!
//! Whoever kills a client that is not healthy yet had a reason, and the likeliest one is that it hangs, maybe
//! in Lyracord's code. So every end counts there but a clean one. Killing a healthy client is the user's own
//! act and says nothing about Lyracord. A logout that kills Discord in its first 30 seconds counts as a
//! failed start, and the next good start forgets it.
//!
//! A start that hangs while the user waits has no end yet. The launcher tells the user about it and what to do;
//! it never ends the client by itself.
//!
//! # What follows
//!
//! - *The site*: only this site is off from the next start on. Both counters go back to 0.
//! - *Failed start*: the second one in a row starts the recovery.
//! - *Crash*: the third one in a row starts the recovery. A failed start does not come from a client
//!   that was healthy, so reaching `Healthy` sets the counter of failed starts back to 0.
//! - *Clean*: both counters go back to 0.
//! - *Nothing*: both counters stay.
//!
//! In recovery the client starts without any hook and without third-party plugins. The settings are
//! not touched. How the client ends then is ignored, because it cannot be Lyracord's doing.
//!
//! The recovery and every site that is off end with a new version of Phoenix or Lyracord, or with
//! [`State::reset`], which is `lyracord launch --normal`. Phoenix builds expire after two weeks, so a
//! crash that has nothing to do with Lyracord never keeps it off for long.
//!
//! A version is new only once: the file knows the last ones that were here. So the counters survive when two
//! versions take turns, whichever program writes them, such as a launcher and a library that do not belong
//! together. The launcher refuses such a library anyway. For the same reason a file that a newer Lyracord wrote
//! in another form is not written over; to this one it is a file that cannot be read.
//!
//! A damaged file counts as one failed start: the crash that damaged it may be the one that matters. What
//! cannot be read at all keeps Lyracord off until `--normal`, which sets it aside.
//!
//! # A client that starts itself again
//!
//! It keeps Lyracord, and the launcher follows it. Each such run has a marker of its own, and how it breaks
//! counts like for any other. But it belongs to the start before it, so going well proves nothing: it sets
//! no counter back. Otherwise the crash screen, which the user closes, would excuse every crash. A client that
//! only replaces its program and keeps its process has not ended at all.

mod file;
mod state;
#[cfg(test)]
mod tests;
mod versions;

pub use file::{ProcessLock, RecoveryFile, launched_client};
pub use state::{End, Reason, Run, Stage, State};
pub use versions::Versions;

pub use crate::system::boot_id;
