//! Gives the client a sign-in of its own.
//!
//! On Linux the client names its records in the desktop's keyring by the account, so this client and a
//! regular Discord would use the same ones. `lyracord_secrets` stands between this client and the session
//! bus and keeps them apart, also in starts without Lyracord's library. It ends when the client and its
//! restarts have ended. **No start gives the client a keyring without it**:
//!
//! | Keyring of the desktop | No regular Discord found | Beside a regular Discord |
//! | --- | --- | --- |
//! | gnome-keyring | a sign-in of its own | a sign-in of its own |
//! | none | behind the proxy; no sign-in is kept | behind the proxy; no sign-in is kept |
//! | another, such as KWallet or KeePassXC | behind the proxy; no sign-in is kept | not started |
//! | unknown: no bus, no answer, or no proxy | without a session bus; no sign-in is kept | not started |
//!
//! A profile on the disk is only a sign. A regular Discord can be elsewhere or come later, and its first
//! sign-in would then meet the record of this client. So the left column is as strict about the keyring as the
//! right one: the proxy lets the client reach gnome-keyring and no other, also when one comes up later.
//!
//! A browser that the client opens is at the user's own bus in every cell: the library sees to it, and without
//! the library the links of [`openers`], which need a private folder and no proxy. When there is no such folder
//! in any of several places, the client still starts, and the user is told that the browser has no session bus.
//! It never gets the bus through the client, because the client could then reach the keyring as well.

use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use lyracord_core::paths::Paths;
use lyracord_core::{files, session};
use lyracord_secrets::{Keyring, Proxy, StartError, keyring, session_bus};
use thiserror::Error;

use super::notify;
use crate::openers;

/// An address at which nothing can ever be.
const NO_BUS: &str = "unix:path=/dev/null/bus";

/// How many folders in the data folder are tried for the links. A new one works as long as anything can be
/// written there, and without that hardly a client starts.
const DATA_FOLDERS: usize = 10;

/// Why the client has no keyring that keeps its sign-in.
#[derive(Debug, Error)]
pub enum Missing {
    #[error("this desktop has no keyring")]
    Keyring,
    #[error(
        "a sign-in of its own is only proven with gnome-keyring, and this desktop has another keyring"
    )]
    ProvenKeyring,
    #[error("no session bus is known")]
    Bus,
    #[error(transparent)]
    Proxy(#[from] StartError),
}

impl Missing {
    /// Whether the client may start beside a regular Discord all the same.
    pub fn is_safe_beside_regular(&self) -> bool {
        matches!(self, Self::Keyring)
    }
}

/// The bus of one client. Dropped, it ends.
pub struct SignIn {
    proxy: Option<Proxy>,
    /// `None` when a sign-in is kept.
    pub missing: Option<Missing>,
    users_bus: Option<OsString>,
    path: Option<OsString>,
}

impl SignIn {
    pub fn start(paths: &Paths) -> Self {
        // This process can have been started by a program that got the client's environment.
        let own = session::users_own(|name| env::var_os(name));
        let users = |name: &str| match own.iter().find(|(known, _)| *known == name) {
            Some((_, value)) => value.clone(),
            None => env::var_os(name),
        };
        let users_bus = users(session::BUS).filter(|bus| !bus.is_empty());
        let runtime = env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|folder| folder.is_absolute() && folder.is_dir());
        let bus = session_bus(users_bus.as_deref(), runtime.as_deref());
        let folder =
            runtime.map_or_else(|| paths.data.join("run"), |folder| folder.join("lyracord"));
        let (proxy, missing) = match start_proxy(&folder, bus.as_deref()) {
            Ok((proxy, missing)) => (Some(proxy), missing),
            Err(missing) => (None, Some(missing)),
        };
        let path = users("PATH").and_then(|path| {
            openers::prepare(link_folders(folder, paths), &path)
                .inspect_err(|error| {
                    eprintln!(
                        "note: without Lyracord in Discord, a browser that Discord opens has no session bus or \
                         loses it later: {error}"
                    );
                })
                .ok()
        });
        Self {
            proxy,
            missing,
            users_bus,
            path,
        }
    }

    pub fn give_to(&self, command: &mut Command) {
        let address = self.proxy.as_ref().map_or(NO_BUS, Proxy::address);
        command.env(session::BUS, address).env(
            session::USERS_BUS,
            self.users_bus.clone().unwrap_or_default(),
        );
        if let Some(path) = &self.path {
            command.env("PATH", path);
        }
    }

    /// Says once why Discord asks for a sign-in, and again when the reason changes. `was_used` tells whether the
    /// client has run before. Nothing is read from the keyring for that.
    pub fn explain_once(&self, paths: &Paths, was_used: bool) {
        let (state, text) = match &self.missing {
            None => (
                "kept",
                was_used.then(|| {
                    let text = "It now keeps a sign-in of its own, so signing in or out here no longer touches a \
                                regular Discord on this computer. Your earlier sign-in was not read, changed or removed.";
                    ("Discord may ask you to sign in once more", text.to_owned())
                }),
            ),
            Some(why) => (
                "not kept",
                Some((
                    "Discord cannot remember your sign-in here",
                    format!(
                        "So it asks for it at every start: {why}. It is kept away from any keyring that cannot be used \
                         safely. A sign-in that you have there was not read, changed or removed."
                    ),
                )),
            ),
        };
        let told = paths.own_sign_in();
        if fs::read(&told).is_ok_and(|told| told == state.as_bytes()) {
            return;
        }
        if let Some((title, text)) = text {
            notify::show(title, &text);
        }
        if let Err(error) = files::replace(&told, state.as_bytes()) {
            // It is then said again, which does no harm.
            eprintln!("note: {} cannot be written: {error}", told.display());
        }
    }
}

/// Where the links to the openers can be: beside the socket of the proxy, in the data folder, or in the
/// system's folder for temporary files.
fn link_folders(runtime: PathBuf, paths: &Paths) -> impl Iterator<Item = PathBuf> {
    let data = (0..DATA_FOLDERS).map(|number| match number {
        0 => paths.data.join("run"),
        number => paths.data.join(format!("run.{number}")),
    });
    let user = rustix::process::geteuid().as_raw();
    let temporary = env::temp_dir().join(format!("lyracord-{user}"));
    [runtime].into_iter().chain(data).chain([temporary])
}

/// The proxy, and why it keeps no sign-in all the same.
fn start_proxy(folder: &Path, bus: Option<&str>) -> Result<(Proxy, Option<Missing>), Missing> {
    let bus = bus.ok_or(Missing::Bus)?;
    let missing = match keyring(bus)? {
        Keyring::Gnome => None,
        Keyring::Missing => Some(Missing::Keyring),
        Keyring::Other => Some(Missing::ProvenKeyring),
    };
    Ok((Proxy::start(folder, bus)?, missing))
}
