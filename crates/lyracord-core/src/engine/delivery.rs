//! One event on its way through the plugins.

use std::sync::{Arc, Mutex};

use lyracord_api::Verdict;

use super::event::Event;
use super::lifecycle::Registration;
use super::shared::{Shared, lock};
use super::slot::{Slot, in_plugin};
#[cfg(test)]
use super::tests::deadline::{Point, reach};

/// What is to happen with an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome<E> {
    /// Go on with this event, which plugins may have changed.
    Continue(E),
    /// Drop the event.
    Blocked,
}

struct Progress<E> {
    /// After the last plugin that answered.
    outcome: Outcome<E>,
    /// The plugin that has the event now. An answer is recorded, and this cleared, in one step
    /// under the lock, so the caller finds either the plugin still asked or its answer.
    asked: Option<(Arc<Slot>, Registration)>,
    /// The caller went on, so nothing may change any more.
    finished: bool,
}

/// The working half of an event: it calls the plugins.
#[must_use = "no plugin sees the event before it is run"]
pub struct Delivery<E: Event> {
    shared: Arc<Shared>,
    progress: Arc<Mutex<Progress<E>>>,
    /// It began inside a plugin's call. That call may wait for it, on whatever thread it runs.
    nested: bool,
}

/// The waiting half of an event: it has the result at any time, also while a plugin is busy.
///
/// Both ways to take the result return at once and never wait for a plugin. An answer counts
/// when the engine has recorded it, which it does right after the plugin returned. What counted
/// before is in the result; nothing changes the result afterwards.
#[must_use = "it holds the result"]
pub struct Pending<E: Event> {
    progress: Arc<Mutex<Progress<E>>>,
}

pub(super) fn begin<E: Event>(shared: Arc<Shared>, event: E) -> (Delivery<E>, Pending<E>) {
    let progress = Arc::new(Mutex::new(Progress {
        outcome: Outcome::Continue(event),
        asked: None,
        finished: false,
    }));
    let pending = Pending {
        progress: Arc::clone(&progress),
    };
    let delivery = Delivery {
        shared,
        progress,
        nested: in_plugin(),
    };
    (delivery, pending)
}

impl<E: Event> Delivery<E> {
    /// Asks one plugin after the other. Returns after the last one, after a block, or after
    /// the plugin that was busy when the other half went on. A plugin that hangs holds this
    /// thread for good.
    ///
    /// A plugin that is busy with something else is waited for, but passed by after five
    /// seconds, or at once when the event began or runs inside a plugin's call.
    pub fn run(self) {
        for slot in self.shared.slots() {
            let event = match &*lock(&self.progress) {
                Progress { finished: true, .. }
                | Progress {
                    outcome: Outcome::Blocked,
                    ..
                } => return,
                Progress {
                    outcome: Outcome::Continue(event),
                    ..
                } => event.clone(),
            };
            self.ask(&slot, event);
        }
    }

    fn ask(&self, slot: &Arc<Slot>, event: E) {
        let nested = self.nested || in_plugin();
        let Some(mut plugin) = slot.reserve(&self.shared, &event, nested) else {
            return;
        };
        #[cfg(test)]
        reach(Point::Taken);
        if let Some(registration) = self.start(slot, &event) {
            #[cfg(test)]
            reach(Point::Asked);
            let answer = slot
                .call(&self.shared, E::ACTIVITY, |host| {
                    event.offer(plugin.as_mut(), host)
                })
                .and_then(|verdict| match verdict {
                    Verdict::Pass => Ok(None),
                    Verdict::Block => Ok(Some(Outcome::Blocked)),
                    Verdict::Replace(value) => event
                        .replaced(value)
                        .map(|event| Some(Outcome::Continue(event)))
                        .ok_or_else(|| format!("gave an unusable answer while {}", E::ACTIVITY)),
                });
            #[cfg(test)]
            reach(Point::Returned);
            self.end(slot, registration, answer);
            #[cfg(test)]
            reach(Point::Published);
        }
        slot.put_back(&self.shared, plugin);
    }

    /// Marks the reserved plugin as asked. This step is the start of the call, and nothing but
    /// the call may follow it. `None` when the caller went on meanwhile, or when the plugin may
    /// not get the event any more; then it is passed by without a fault.
    fn start(&self, slot: &Arc<Slot>, event: &E) -> Option<Registration> {
        let mut progress = lock(&self.progress);
        if progress.finished {
            return None;
        }
        slot.admit(&self.shared, event, |registration| {
            progress.asked = Some((Arc::clone(slot), registration));
        })
    }

    /// Records the answer as one step for the other half: whichever of the two takes the lock
    /// first decides whether the plugin was in time. After the caller went on, the outcome has no
    /// reader any more.
    fn end(
        &self,
        slot: &Slot,
        registration: Registration,
        answer: Result<Option<Outcome<E>>, String>,
    ) {
        let (outcome, result) = match answer {
            Ok(outcome) => (outcome, Ok(())),
            Err(reason) => (None, Err(reason)),
        };
        let mut progress = lock(&self.progress);
        progress.asked = None;
        #[cfg(test)]
        reach(Point::Completing);
        let counts = slot.conclude(registration, result);
        #[cfg(test)]
        reach(Point::Concluded);
        if let Some(outcome) = outcome
            && counts
        {
            progress.outcome = outcome;
        }
    }
}

impl<E: Event> Pending<E> {
    /// Whether the worker is in the middle of a step the caller must not see half of.
    #[cfg(test)]
    pub(super) fn would_wait(&self) -> bool {
        self.progress.try_lock().is_err()
    }

    /// Goes on with the value of the last plugin that has answered. A plugin that is still
    /// busy stays enabled; its answer is dropped, and later events wait for it in vain when it
    /// hangs.
    pub fn finish(self) -> Outcome<E> {
        let mut progress = lock(&self.progress);
        progress.finished = true;
        progress.outcome.clone()
    }

    /// Like [`finish`](Self::finish), but the plugin that is still busy with this event becomes
    /// faulted, so that later events pass it by. A plugin that this event was still waiting for,
    /// because something else kept it busy, stays as it is.
    pub fn fault_late(self) -> Outcome<E> {
        let mut progress = lock(&self.progress);
        progress.finished = true;
        if let Some((slot, registration)) = progress.asked.take() {
            slot.fault_late(registration, E::ACTIVITY);
        }
        progress.outcome.clone()
    }
}
