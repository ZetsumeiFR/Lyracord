//! What all plugins of one engine share, and what decides whether one may run.
//!
//! # Locks and waits
//!
//! There are three locks. A thread that holds one takes only those further down:
//!
//! 1. the progress of one event (`delivery.rs`),
//! 2. the inside of one [`Slot`]; never of two at once,
//! 3. the [`World`].
//!
//! A change that takes something away writes the world first and then goes through every slot,
//! under its lock, before it returns. Whoever starts a call does so under the lock of the slot
//! too. So one of the two is first, and a call that is second sees the change.
//!
//! No foreign code runs under a lock: no plugin, not even its destructor, no [`Services`] and
//! no reader of settings. So a lock is held for a few steps only, and a panic leaves nothing
//! half done behind.
//!
//! A thread waits in two places. It holds no lock then, and goes on after
//! [`Shared::longest_wait`] at the latest, because what it waits for may be waiting for it:
//!
//! - an event for a plugin that is busy; it then passes the plugin by. Where a cycle can be
//!   seen, because the event began or runs inside a plugin's call, it does not wait at all.
//! - a read of the settings for its [`Turn`]; it then reports an error.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use lyracord_api::{HostError, LogLevel, Manifest, Permission, PluginId, SiteId};

use super::event::Event;
use super::lifecycle::Wish;
use super::slot::Slot;
use crate::settings::Settings;

/// The default of [`Shared::longest_wait`]. A plugin or a save that takes this long is stuck.
const LONGEST_WAIT: Duration = Duration::from_secs(5);

/// Who made a plugin. That decides whose consent it needs, see [`Permission`], and whether what
/// it says is passed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Part of Lyracord and reviewed with it. Its log lines and error texts are always passed
    /// on, so a built-in implementation of [`Plugin`](lyracord_api::Plugin) must never put
    /// message text, file names or setting values into them.
    BuiltIn,
    /// Its log lines and error texts are passed on only until it is given an event or reads a
    /// setting or its storage. From then on, also after it is turned off and on, the host gets
    /// a fixed text instead, and a fault shows only what the plugin was doing.
    ThirdParty,
    /// Sandboxed plugin; consent must identify the component's exact bytes.
    Component([u8; 32]),
}

/// What the engine passes on for its plugins. It has checked the permission by then; limits
/// are up to the implementation.
///
/// Calls run on the plugin's thread. Services must return promptly and must not perform
/// I/O or wait for an I/O worker. Guest deadlines cannot interrupt a blocked host function.
/// Buffer writes and logs in bounded memory and report persistence errors separately.
/// Implementations may use the engine. A
/// panic here counts as one of the plugin.
pub trait Services: Send + Sync {
    /// The message is free of private data as far as [`Origin`] promises.
    fn log(&self, plugin: &PluginId, level: LogLevel, message: &str);

    /// # Errors
    /// When the storage cannot be read.
    fn storage_get(&self, plugin: &PluginId, key: &str) -> Result<Option<Vec<u8>>, HostError>;

    /// # Errors
    /// Over the size limit, or when nothing can be written.
    fn storage_set(&self, plugin: &PluginId, key: &str, value: &[u8]) -> Result<(), HostError>;

    /// # Errors
    /// When nothing can be written.
    fn storage_remove(&self, plugin: &PluginId, key: &str) -> Result<(), HostError>;
}

pub(super) struct Shared {
    /// Taken while settings are read and spread, so that they take effect in the order in which
    /// they were read.
    pub(super) reading: Turn,
    pub(super) world: Mutex<World>,
    pub(super) services: Box<dyn Services>,
    pub(super) longest_wait: Duration,
    /// Passes on what every plugin says, private or not.
    pub(super) reveals_private_text: bool,
}

/// Lets one thread at a time do something that runs foreign code, for which a lock is unfit.
#[derive(Default)]
pub(super) struct Turn {
    taken: Mutex<bool>,
    free: Condvar,
}

pub(super) struct TurnGuard<'turn>(&'turn Turn);

impl Turn {
    /// `None` when nobody gave it back in time.
    pub(super) fn take(&self, longest_wait: Duration) -> Option<TurnGuard<'_>> {
        let (mut taken, _) = self
            .free
            .wait_timeout_while(lock(&self.taken), longest_wait, |taken| *taken)
            .unwrap_or_else(PoisonError::into_inner);
        (!std::mem::replace(&mut *taken, true)).then(|| TurnGuard(self))
    }
}

impl Drop for TurnGuard<'_> {
    fn drop(&mut self) {
        *lock(&self.0.taken) = false;
        self.0.free.notify_one();
    }
}

/// The present, as the caller last told it.
#[derive(Default)]
pub(super) struct World {
    pub(super) settings: Settings,
    pub(super) ready_sites: BTreeSet<SiteId>,
    pub(super) slots: BTreeMap<PluginId, Arc<Slot>>,
}

/// See the top of this file for the order.
pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    pub(super) fn new(services: Box<dyn Services>, reveals_private_text: bool) -> Self {
        Self {
            reading: Turn::default(),
            world: Mutex::default(),
            services,
            longest_wait: LONGEST_WAIT,
            reveals_private_text,
        }
    }

    /// In id order.
    pub(super) fn slots(&self) -> Vec<Arc<Slot>> {
        lock(&self.world).slots.values().cloned().collect()
    }
}

impl World {
    /// Also used by permission-free imports: an old component must not keep reading its
    /// settings after consent moved to another file while a call was in flight.
    pub(super) fn consented(&self, slot: &Slot) -> bool {
        match slot.origin {
            Origin::Component(hash) => self.settings.wasm_sha256(&slot.manifest.id) == Some(hash),
            Origin::BuiltIn | Origin::ThirdParty => true,
        }
    }
    /// Whether the plugin may use the permission at this moment.
    pub(super) fn allows(&self, slot: &Slot, permission: Permission) -> bool {
        slot.manifest.permissions.contains(&permission)
            && self.consented(slot)
            && match slot.origin {
                Origin::BuiltIn => true,
                Origin::ThirdParty | Origin::Component(_) => self
                    .settings
                    .granted(&slot.manifest.id)
                    .contains(&permission),
            }
    }

    /// Whether the event may go to the plugin at this moment, as far as sites and permissions
    /// tell.
    pub(super) fn opens<E: Event>(&self, slot: &Slot, event: &E) -> bool {
        let Manifest {
            required_sites,
            optional_sites,
            ..
        } = &slot.manifest;
        (required_sites.contains(&E::SITE) || optional_sites.contains(&E::SITE))
            && self.ready_sites.contains(&E::SITE)
            && self.allows(slot, event.needed_permission())
    }

    pub(super) fn wish(&self, slot: &Slot) -> Wish {
        if !self.settings.is_wanted(&slot.manifest.id) {
            return Wish::Off;
        }
        if !self.consented(slot) {
            return Wish::Blocked(format!(
                "this file needs your consent: run `lyracord plugin enable {}`",
                slot.manifest.id
            ));
        }
        let sites: Vec<&str> = slot
            .manifest
            .required_sites
            .difference(&self.ready_sites)
            .map(|site| site.as_str())
            .collect();
        if !sites.is_empty() {
            return Wish::Blocked(format!("not ready in Discord: {}", sites.join(", ")));
        }
        let permissions: Vec<&str> = slot
            .manifest
            .permissions
            .iter()
            .filter(|one| !self.allows(slot, **one))
            .map(|one| one.as_str())
            .collect();
        if !permissions.is_empty() {
            return Wish::Blocked(format!(
                "needs your permission: {}. Run `lyracord plugin enable {}`",
                permissions.join(", "),
                slot.manifest.id
            ));
        }
        Wish::On
    }
}
