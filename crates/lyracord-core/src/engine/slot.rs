//! One plugin and the only way to call it.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use lyracord_api::{Host, Manifest, Plugin, PluginError};

use super::event::Event;
use super::host::PluginHost;
use super::lifecycle::{Lifecycle, PluginState, Registration, Step, Wish};
use super::shared::{Origin, Shared, lock};
#[cfg(test)]
use super::tests::deadline::{Point, reach};

/// The longest part of a plugin's own error text that is shown, in characters.
const MAX_ERROR: usize = 200;

thread_local! {
    static IN_PLUGIN: Cell<bool> = const { Cell::new(false) };
}

pub(super) struct Slot {
    pub(super) manifest: Manifest,
    pub(super) origin: Origin,
    inner: Mutex<Inner>,
    /// Told whenever the plugin is free again or is to stop.
    changed: Condvar,
    /// The plugin was given an event, a setting or stored data. This is never taken back: the
    /// same object, or its storage, may remember it at the next start.
    saw_private_data: AtomicBool,
}

struct Inner {
    lifecycle: Lifecycle,
    /// Missing while a call runs. Whoever took it is the only one who can call the plugin.
    plugin: Option<Box<dyn Plugin>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let plugin = self.plugin.take();
        contain(|| drop(plugin));
    }
}

/// Whether this thread is inside a call into some plugin.
pub(super) fn in_plugin() -> bool {
    IN_PLUGIN.get()
}

/// Runs foreign code, which includes dropping a plugin. `None` means that it panicked.
pub(super) fn contain<T>(call: impl FnOnce() -> T) -> Option<T> {
    // A plugin that panicked is not called again before it is started afresh.
    match catch_unwind(AssertUnwindSafe(call)) {
        Ok(value) => Some(value),
        Err(payload) => {
            // It may hold private text, and dropping it may panic again.
            std::mem::forget(payload);
            None
        }
    }
}

impl Slot {
    pub(super) fn new(plugin: Box<dyn Plugin>, manifest: Manifest, origin: Origin) -> Self {
        Self {
            manifest,
            origin,
            inner: Mutex::new(Inner {
                lifecycle: Lifecycle::new(),
                plugin: Some(plugin),
            }),
            changed: Condvar::new(),
            saw_private_data: AtomicBool::new(false),
        }
    }

    /// Whether a change to this plugin could not be made now.
    #[cfg(test)]
    pub(super) fn would_wait(&self) -> bool {
        self.inner.try_lock().is_err()
    }

    pub(super) fn state(&self) -> PluginState {
        lock(&self.inner).lifecycle.state().clone()
    }

    pub(super) fn start_generation(&self, shared: &Shared) -> Option<u64> {
        let inner = lock(&self.inner);
        let generation = inner.lifecycle.start_generation()?;
        (lock(&shared.world).wish(self) == Wish::On).then_some(generation)
    }

    /// Takes over what the world asks now. Calls nothing; [`settle`](Self::settle) does.
    pub(super) fn refresh(&self, shared: &Shared, settings_changed: bool) {
        let mut inner = lock(&self.inner);
        let wish = lock(&shared.world).wish(self);
        inner.lifecycle.set_wish(wish);
        if settings_changed {
            inner.lifecycle.settings_changed();
        }
        self.changed.notify_all();
    }

    /// Makes the calls that bring the plugin where it should be. When another call is running,
    /// its thread does that afterwards.
    pub(super) fn settle(&self, shared: &Shared) {
        let plugin = lock(&self.inner).plugin.take();
        if let Some(plugin) = plugin {
            self.put_back(shared, plugin);
        }
    }

    /// Frees the plugin, after the calls that became necessary meanwhile.
    pub(super) fn put_back(&self, shared: &Shared, mut plugin: Box<dyn Plugin>) {
        let mut inner = lock(&self.inner);
        while let Some(step) = inner.lifecycle.next() {
            drop(inner);
            let mut result = match step {
                Step::Enable => self.call(shared, "starting", |host| plugin.enable(host)),
                Step::Disable => self.call(shared, "stopping", |host| plugin.disable(host)),
                Step::SettingsChanged => self.call(shared, "reading its new settings", |host| {
                    plugin.settings_changed(host)
                }),
            };
            inner = lock(&self.inner);
            if step == Step::Enable && matches!(self.origin, Origin::Component(_)) {
                inner.lifecycle.set_wish(lock(&shared.world).wish(self));
                if inner.lifecycle.state() == &PluginState::Disabling {
                    // This attempt lost admission while it was outside the
                    // lock. Its old error cannot fault the replacement wish.
                    result = Ok(());
                }
            }
            inner.lifecycle.conclude(Some(step), result);
        }
        inner.plugin = Some(plugin);
        self.changed.notify_all();
    }

    /// Reserves the plugin for one event. That gives no right to call it: see
    /// [`admit`](Self::admit). A busy plugin is passed by after the longest wait, and at once
    /// when the event is `nested`: it began inside a plugin's call, which may be the very one
    /// that keeps this plugin busy or that this plugin waits for.
    pub(super) fn reserve(
        &self,
        shared: &Shared,
        event: &impl Event,
        nested: bool,
    ) -> Option<Box<dyn Plugin>> {
        let inner = lock(&self.inner);
        // Only so that nobody waits for a plugin that would not get the event anyway.
        self.receives(shared, &inner, event)?;
        let longest_wait = if nested {
            Duration::ZERO
        } else {
            shared.longest_wait
        };
        let (mut inner, _) = self
            .changed
            .wait_timeout_while(inner, longest_wait, |inner| {
                inner.lifecycle.registration().is_some() && inner.plugin.is_none()
            })
            .unwrap_or_else(PoisonError::into_inner);
        inner.plugin.take()
    }

    /// Starts the call for an event, when the plugin may get it at this moment, by letting the
    /// caller, who has reserved the plugin, mark it as `asked`. No withdrawal can return between
    /// the check and the mark, because it needs the lock that is held here.
    pub(super) fn admit(
        &self,
        shared: &Shared,
        event: &impl Event,
        asked: impl FnOnce(Registration),
    ) -> Option<Registration> {
        let inner = lock(&self.inner);
        let registration = self.receives(shared, &inner, event)?;
        #[cfg(test)]
        reach(Point::Checked);
        self.expect_private_data();
        asked(registration);
        Some(registration)
    }

    /// The registration under which the plugin gets the event now, if it does.
    fn receives(&self, shared: &Shared, inner: &Inner, event: &impl Event) -> Option<Registration> {
        let registration = inner.lifecycle.registration()?;
        lock(&shared.world)
            .opens(self, event)
            .then_some(registration)
    }

    /// Records how an event ended. `false` when the answer does not count, because the plugin
    /// failed or was stopped since it got this registration.
    pub(super) fn conclude(&self, registration: Registration, result: Result<(), String>) -> bool {
        let mut inner = lock(&self.inner);
        inner.lifecycle.conclude(None, result);
        inner.lifecycle.registration() == Some(registration)
    }

    /// Gives up a plugin that is still busy with an event it got under this registration.
    pub(super) fn fault_late(&self, registration: Registration, activity: &str) {
        let mut inner = lock(&self.inner);
        if inner.lifecycle.registration() == Some(registration) {
            inner
                .lifecycle
                .fault(format!("did not answer in time while {activity}"));
            self.changed.notify_all();
        }
    }

    /// To be told before the plugin is given any private data.
    pub(super) fn expect_private_data(&self) {
        self.saw_private_data.store(true, Ordering::Relaxed);
    }

    /// The one rule for everything a plugin says: whether it can be passed on.
    pub(super) fn may_speak(&self, shared: &Shared) -> bool {
        shared.reveals_private_text
            || match self.origin {
                Origin::BuiltIn => true,
                Origin::ThirdParty | Origin::Component(_) => {
                    !self.saw_private_data.load(Ordering::Relaxed)
                }
            }
    }

    /// Calls the plugin, which the caller took. The error is the reason to show.
    pub(super) fn call<T>(
        &self,
        shared: &Shared,
        activity: &str,
        call: impl FnOnce(&dyn Host) -> Result<T, PluginError>,
    ) -> Result<T, String> {
        let host = PluginHost { slot: self, shared };
        let outer = IN_PLUGIN.replace(true);
        let result = contain(|| call(&host));
        IN_PLUGIN.set(outer);
        match result {
            None => Err(format!("crashed while {activity}")),
            Some(Ok(value)) => Ok(value),
            Some(Err(PluginError(text))) => {
                let shown: String = if self.may_speak(shared) {
                    text.chars()
                        .take(MAX_ERROR)
                        .map(|one| if one.is_control() { ' ' } else { one })
                        .collect()
                } else {
                    String::new()
                };
                Err(if shown.trim().is_empty() {
                    format!("failed while {activity}")
                } else {
                    format!("failed while {activity}: {shown}")
                })
            }
        }
    }
}
