//! What the client may say to the secret service, and what it gets to hear.
//!
//! The client reaches only its own records, those with the name [`names::OWN`]. It knows them under
//! the regular name. Records of a regular client, and of any other program, do not exist for it: it
//! cannot make, find, read, change, lock or delete one.
//!
//! An object path is never read as a keyring would read it, because the two could differ. It counts
//! only letter by letter, as [`Guard::accept`] says, and only the secret service itself can vouch
//! for it.

mod guard;
mod names;
mod paths;
mod replies;
mod requests;

pub(crate) use guard::{Found, Guard};
pub(crate) use replies::{Reply, reply, signal};
pub(crate) use requests::request;

use crate::message::{Kind, Message};

/// The names of gnome-keyring. Every secret service has the first one, and only it has the second.
const DESTINATIONS: [&str; 2] = ["org.freedesktop.secrets", "org.gnome.keyring"];

/// Whether a message of the client, or a signal for it, belongs to the secret service. Its records
/// are all below one path, whatever name of the service a message uses.
pub(crate) fn concerns(message: &Message) -> bool {
    let is_reply = message.kind == Kind::Reply;
    let to_service = message
        .destination
        .as_deref()
        .is_some_and(|name| DESTINATIONS.contains(&name));
    let below = message.path.as_deref().is_some_and(paths::is_secret);
    let speaks = message.interface.as_deref().is_some_and(|interface| {
        interface.starts_with("org.freedesktop.Secret.")
            || interface.starts_with("org.gnome.keyring.")
    });
    !is_reply && (to_service || below || speaks)
}
