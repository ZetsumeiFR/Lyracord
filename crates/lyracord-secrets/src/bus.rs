//! What the client may ask the bus itself.
//!
//! It gets no more power over the messages of other programs than it needs. A method that is not in
//! this list is refused, so one that a later bus adds is, too.
//!
//! | Methods | | Why |
//! | --- | --- | --- |
//! | `Hello`, `GetId`, `Ping`, `GetMachineId`, `Introspect`, `Get`, `GetAll` | yes | about the bus and the connection |
//! | `ListNames`, `ListActivatableNames`, `NameHasOwner`, `GetNameOwner`, `ListQueuedOwners` | yes | who is there |
//! | `GetConnectionUnixUser`, `GetConnectionUnixProcessID`, `GetConnectionCredentials`, `GetConnectionSELinuxSecurityContext`, `GetConnectionAppArmorSecurityContext`, `GetAdtAuditSessionData` | yes | who it is |
//! | `StartServiceByName` | yes | a call to the service starts it as well |
//! | `RequestName` | some names | messages to that name reach the client, see [`may_own`] |
//! | `ReleaseName` | yes | only gives up a name of its own |
//! | `AddMatch` | no `eavesdrop` | eavesdropping shows messages to others, secrets included |
//! | `RemoveMatch` | yes | only a rule of its own |
//! | `BecomeMonitor` | no | shows all messages |
//! | `UpdateActivationEnvironment` | no | changes how the bus starts other programs, the keyring too |
//! | `ReloadConfig`, `Set`, `Debug.Stats`, and all others | no | the bus belongs to all programs |

use crate::{
    message::{Kind, Message},
    refusal::Refusal,
    values,
};

const BUS: &str = "org.freedesktop.DBus";

/// Names of the desktop: the keyring, its password prompt, wallets, portals, notifications.
const DESKTOP: [&str; 4] = ["org.freedesktop.", "org.gnome.", "org.kde.", "org.a11y."];
/// A tray icon, which programs own there nevertheless.
const TRAY: [&str; 2] = [
    "org.kde.StatusNotifierItem-",
    "org.freedesktop.StatusNotifierItem-",
];

/// Refuses a call to the bus that is not in the list. The bus also takes calls without a
/// destination, and at any path.
pub(crate) fn check(message: &Message) -> Result<(), Refusal> {
    if message.kind != Kind::Call
        || message
            .destination
            .as_deref()
            .is_some_and(|name| name != BUS)
    {
        return Ok(());
    }
    let interface = message.interface.as_deref().unwrap_or(BUS);
    let allowed = match (interface, message.member.as_deref().unwrap_or_default()) {
        (BUS, "Hello" | "GetId") => true,
        (
            BUS,
            "ListNames"
            | "ListActivatableNames"
            | "NameHasOwner"
            | "GetNameOwner"
            | "ListQueuedOwners",
        ) => true,
        (
            BUS,
            "GetConnectionUnixUser"
            | "GetConnectionUnixProcessID"
            | "GetConnectionCredentials"
            | "GetConnectionSELinuxSecurityContext"
            | "GetConnectionAppArmorSecurityContext"
            | "GetAdtAuditSessionData",
        ) => true,
        (BUS, "StartServiceByName" | "ReleaseName" | "RemoveMatch") => true,
        (BUS, "RequestName") => may_own(&values::read::<(String, u32)>(message)?.0),
        (BUS, "AddMatch") => !values::read::<String>(message)?.contains("eavesdrop"),
        ("org.freedesktop.DBus.Peer", "Ping" | "GetMachineId") => true,
        ("org.freedesktop.DBus.Introspectable", "Introspect") => true,
        ("org.freedesktop.DBus.Properties", "Get" | "GetAll") => true,
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(Refusal::denied())
    }
}

/// Whether the client may own a name, now or from the queue. Programs send what they have for the
/// owner of a name of the desktop, so that is never the client. Names like those of media players
/// and of programs are free.
fn may_own(name: &str) -> bool {
    TRAY.iter().any(|tray| name.starts_with(tray))
        || !DESKTOP.iter().any(|desktop| name.starts_with(desktop))
}
