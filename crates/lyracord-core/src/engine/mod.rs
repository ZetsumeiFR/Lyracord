//! Runs the plugins: starts and stops them, and takes events through them.
//!
//! The engine does no input or output, and it knows time only to bound its own waits. Its
//! caller tells it which sites are ready and what the settings say, brings the events, and does
//! what [`Services`] asks.
//!
//! What always holds:
//!
//! 1. A plugin is called by one thread at a time, and no lock is held meanwhile. A thread that
//!    changes settings or sites never waits for a call: when the plugin is busy, its state
//!    changes at once and the thread that is calling it stops it afterwards.
//! 2. An event waits for a plugin that is busy, but not forever, and passes one by that is not
//!    [`Enabled`](PluginState::Enabled). An event that began inside a plugin's call, on whatever
//!    thread it runs, passes every busy plugin by at once. A callback that hands the engine to a
//!    thread of its own and waits for it leaves no trace of that; only the bound ends such a
//!    wait. So a callback should not wait for another thread.
//! 3. An answer counts only when the plugin stayed enabled from the question to the answer.
//!    Starting it again in between does not make an old answer count. It is recorded in one
//!    step, so a caller that goes on gets all of it or nothing.
//! 4. A panic, an error or an unusable answer makes that plugin
//!    [`Faulted`](PluginState::Faulted) and changes nothing else. It is not called again, not
//!    even to stop it, before the user turns it off and on. So
//!    [`enable`](lyracord_api::Plugin::enable) must also work on what a failure left behind.
//! 5. What was taken away stays away. Once a call that withdraws a permission, turns a plugin
//!    off or reports a site as gone has returned, no call into a plugin starts that carries what
//!    is not allowed any more:
//!    - An event call starts when the plugin is marked as asked. In that same step the engine
//!      checks that the plugin is enabled, that the site is ready and that the permission is
//!      granted. Reserving or waiting for a plugin before gives no right. When the check fails,
//!      the plugin is passed by without a fault, and the event goes on as it was.
//!    - `enable` and `settings_changed` start only while the plugin is wanted and may run.
//!      `disable` may start at any time. These three carry no data.
//!    - A call that had started before may finish; its answer counts by rule 3. Each of its
//!      calls to the host checks the grants anew, and a stored value is checked again after it
//!      was read. A plugin's own settings and its log need no permission.
//! 6. Nothing that a panic said is passed on. Log lines and error texts are passed on by the
//!    rule of [`Origin`]: always from a built-in plugin, which must keep private data out of
//!    them, and from a third-party one only before it is given any.
//!
//! # When a plugin hangs
//!
//! These return without waiting for any plugin, whatever plugins do: [`Engine::begin`],
//! [`Pending::finish`], [`Pending::fault_late`] and [`Engine::plugins`]. A caller with a time
//! limit, such as a site on Discord's interface thread, uses only these, and leaves
//! [`Delivery::run`] to another thread.
//!
//! These call plugins on the calling thread and hang with them: [`Delivery::run`],
//! [`Engine::deliver`], [`Engine::register`], [`Engine::update_settings`] and
//! [`Engine::set_ready_sites`]. Never call them from Discord's interface thread. They do not
//! wait for a call that another thread makes, except for the bounded waits of an event and of
//! `update_settings`.
//!
//! A thread inside a plugin that hangs is lost, because no thread can be stopped from outside.
//! [`Pending::fault_late`], or the user turning the plugin off, keeps others from joining it.
//!
//! The engine catches a panic but cannot keep the process's panic hook from printing it first.
//! The host must set a hook that leaves the message out.

mod activation;
mod delivery;
mod event;
mod host;
mod lifecycle;
mod shared;
mod slot;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::Arc;

use lyracord_api::{Manifest, Plugin, PluginId, SiteId};
use thiserror::Error;

pub use activation::{ComponentStart, WeakEngine};
pub use delivery::{Delivery, Outcome, Pending};
pub use event::Event;
pub use lifecycle::PluginState;
pub use shared::{Origin, Services};

use crate::settings::Settings;
use shared::{Shared, lock};
use slot::{Slot, contain};

/// Why a plugin was not registered.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RegisterError {
    #[error("there is already a plugin {0}")]
    Taken(PluginId),
    #[error("the plugin crashed while describing itself")]
    NoManifest,
}

/// Why new settings did not take effect.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UpdateError<ReadError> {
    /// Another thread has been reading the settings for five seconds, or the caller is itself
    /// inside such a read. Nothing was read.
    #[error("Lyracord is still busy with an earlier change of the settings")]
    Busy,
    #[error(transparent)]
    Read(ReadError),
}

/// A registered plugin as it is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInfo {
    pub manifest: Manifest,
    pub origin: Origin,
    pub state: PluginState,
}

/// All plugins. A clone is another handle to the same ones.
#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
}

impl Engine {
    /// Without plugins, without a ready site and with default settings.
    pub fn new(services: impl Services + 'static) -> Self {
        Self {
            shared: Arc::new(Shared::new(Box::new(services), false)),
        }
    }

    /// Like [`new`](Self::new), but passes on every text of every plugin, also when it repeats
    /// messages or settings. Only for a plugin author's own tests with made-up data, never for
    /// an engine that is given real events.
    pub fn revealing_private_text(services: impl Services + 'static) -> Self {
        Self {
            shared: Arc::new(Shared::new(Box::new(services), true)),
        }
    }

    /// Adds a plugin and starts it when it is wanted and can run. The first plugin with an id
    /// keeps it, so register the built-in ones first.
    ///
    /// # Errors
    /// When the id is taken or the plugin has no readable manifest.
    pub fn register(&self, plugin: Box<dyn Plugin>, origin: Origin) -> Result<(), RegisterError> {
        let Some(manifest) = contain(|| plugin.manifest().clone()) else {
            contain(|| drop(plugin));
            return Err(RegisterError::NoManifest);
        };
        // From here on the slot drops the plugin, which keeps a panic inside.
        let slot = Arc::new(Slot::new(plugin, manifest, origin));
        {
            let mut world = lock(&self.shared.world);
            let id = &slot.manifest.id;
            if world.slots.contains_key(id) {
                return Err(RegisterError::Taken(id.clone()));
            }
            world.slots.insert(id.clone(), Arc::clone(&slot));
        }
        slot.refresh(&self.shared, false);
        slot.settle(&self.shared);
        Ok(())
    }

    /// Reads the settings with `read` and applies them. Reading has to happen inside, for
    /// example with [`SettingsStore::load`](crate::settings::SettingsStore::load) or
    /// [`update`](crate::settings::SettingsStore::update): the engine lets one thread read at a
    /// time, so that an older state, with permissions withdrawn since, cannot replace a newer
    /// one.
    ///
    /// On return every plugin is where it should be, except those busy in another thread.
    ///
    /// # Errors
    /// Those of `read`, or when another read does not end. Nothing has changed then.
    pub fn update_settings<ReadError>(
        &self,
        read: impl FnOnce() -> Result<Settings, ReadError>,
    ) -> Result<(), UpdateError<ReadError>> {
        let turn = self
            .shared
            .reading
            .take(self.shared.longest_wait)
            .ok_or(UpdateError::Busy)?;
        let new = read().map_err(UpdateError::Read)?;
        let old = std::mem::replace(&mut lock(&self.shared.world).settings, new.clone());
        let slots = self.shared.slots();
        for slot in &slots {
            let changed = slot.manifest.settings.specs().iter().any(|spec| {
                old.value(&slot.manifest, &spec.key) != new.value(&slot.manifest, &spec.key)
            });
            slot.refresh(&self.shared, changed);
        }
        drop(turn);
        self.settle(&slots);
        Ok(())
    }

    /// Tells which sites work now; all others do not. Returns like
    /// [`update_settings`](Self::update_settings).
    pub fn set_ready_sites(&self, sites: BTreeSet<SiteId>) {
        lock(&self.shared.world).ready_sites = sites;
        let slots = self.shared.slots();
        for slot in &slots {
            slot.refresh(&self.shared, false);
        }
        self.settle(&slots);
    }

    fn settle(&self, slots: &[Arc<Slot>]) {
        for slot in slots {
            slot.settle(&self.shared);
        }
    }

    /// Every registered plugin, in id order.
    pub fn plugins(&self) -> Vec<PluginInfo> {
        self.shared
            .slots()
            .iter()
            .map(|slot| PluginInfo {
                manifest: slot.manifest.clone(),
                origin: slot.origin,
                state: slot.state(),
            })
            .collect()
    }

    /// Takes an event through the plugins, in id order, however long they need. A caller with
    /// a time limit uses [`begin`](Self::begin).
    pub fn deliver<E: Event>(&self, event: E) -> Outcome<E> {
        let (delivery, pending) = self.begin(event);
        delivery.run();
        pending.finish()
    }

    /// Splits an event into the half that works and the half that waits, for two threads.
    ///
    /// ```
    /// # use lyracord_core::engine::{Engine, Outcome};
    /// # use std::{sync::mpsc, thread, time::Duration};
    /// # fn send(engine: &Engine, event: lyracord_api::MessageSend) -> Outcome<lyracord_api::MessageSend> {
    /// let (delivery, pending) = engine.begin(event);
    /// let (done, wait) = mpsc::channel();
    /// thread::spawn(move || {
    ///     delivery.run();
    ///     done.send(()).ok();
    /// });
    /// match wait.recv_timeout(Duration::from_millis(100)) {
    ///     Ok(()) => pending.finish(),
    ///     Err(_) => pending.fault_late(),
    /// }
    /// # }
    /// ```
    pub fn begin<E: Event>(&self, event: E) -> (Delivery<E>, Pending<E>) {
        delivery::begin(Arc::clone(&self.shared), event)
    }
}
