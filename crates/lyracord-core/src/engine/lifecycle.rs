//! Which state a plugin is in and what has to be called next. Nothing is called here.

/// What a plugin is doing. The reasons can be shown to the user and hold no private text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginState {
    /// The user does not want it.
    Disabled,
    Enabling,
    Enabled,
    Disabling,
    /// Wanted, but something is missing. It starts by itself once that is there.
    Unavailable {
        reason: String,
    },
    /// It failed. It stays off until the user turns it off and on again.
    Faulted {
        reason: String,
    },
}

/// What the settings, the grants and the sites ask of a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Wish {
    Off,
    /// The user wants it, but it cannot run for this reason.
    Blocked(String),
    On,
}

/// The right of a plugin to receive events. Each enabling gives a new one, and it ends the
/// moment the plugin is to stop or fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Registration {
    generation: u64,
}

/// A call that changes what a plugin is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Enable,
    Disable,
    SettingsChanged,
}

/// Switches may come at any time, also during a call; they change the state at once but never
/// call. Whoever has the plugin asks for the [`next`](Self::next) step after each call, so a
/// step that a switch made necessary is made as soon as the plugin is free.
#[cfg_attr(test, derive(Clone))]
pub(super) struct Lifecycle {
    state: PluginState,
    wish: Wish,
    registration: Option<Registration>,
    /// Of the last enable attempt, including one cancelled before registration.
    generation: u64,
    /// The user turned the faulted plugin off or on, so its fault can be forgotten.
    forgiven: bool,
    unread_settings: bool,
}

impl Lifecycle {
    pub(super) fn new() -> Self {
        Self {
            state: PluginState::Disabled,
            wish: Wish::Off,
            registration: None,
            generation: 0,
            forgiven: false,
            unread_settings: false,
        }
    }

    pub(super) fn state(&self) -> &PluginState {
        &self.state
    }

    /// Exists exactly while the plugin is enabled.
    pub(super) fn registration(&self) -> Option<Registration> {
        self.registration
    }

    pub(super) fn start_generation(&self) -> Option<u64> {
        (self.state == PluginState::Enabling).then_some(self.generation)
    }

    pub(super) fn set_wish(&mut self, wish: Wish) {
        let switched = (wish == Wish::Off) != (self.wish == Wish::Off);
        match self.state {
            PluginState::Faulted { .. } => self.forgiven |= switched,
            PluginState::Enabling | PluginState::Enabled if wish != Wish::On => {
                self.registration = None;
                self.state = PluginState::Disabling;
            }
            PluginState::Disabled
            | PluginState::Enabling
            | PluginState::Enabled
            | PluginState::Disabling
            | PluginState::Unavailable { .. } => {}
        }
        self.wish = wish;
    }

    pub(super) fn settings_changed(&mut self) {
        self.unread_settings = true;
    }

    /// The step to make now, by a caller that has the plugin and passes the result to
    /// [`conclude`](Self::conclude). `None` when the plugin is where it should be.
    pub(super) fn next(&mut self) -> Option<Step> {
        loop {
            match (&self.state, &self.wish) {
                (PluginState::Faulted { .. }, _) if self.forgiven => {
                    self.forgiven = false;
                    self.state = PluginState::Disabled;
                }
                (PluginState::Faulted { .. }, _) => return None,
                (PluginState::Disabled | PluginState::Unavailable { .. }, Wish::Off) => {
                    self.state = PluginState::Disabled;
                    return None;
                }
                (
                    PluginState::Disabled | PluginState::Unavailable { .. },
                    Wish::Blocked(reason),
                ) => {
                    self.state = PluginState::Unavailable {
                        reason: reason.clone(),
                    };
                    return None;
                }
                (PluginState::Disabled | PluginState::Unavailable { .. }, Wish::On) => {
                    self.state = PluginState::Enabling;
                    self.generation += 1;
                    self.unread_settings = false;
                    return Some(Step::Enable);
                }
                // The call to start it came back well, and nothing has stopped it since.
                (PluginState::Enabling, _) => {
                    self.registration = Some(Registration {
                        generation: self.generation,
                    });
                    self.state = PluginState::Enabled;
                }
                (PluginState::Enabled, _) => {
                    return std::mem::take(&mut self.unread_settings)
                        .then_some(Step::SettingsChanged);
                }
                (PluginState::Disabling, _) => return Some(Step::Disable),
            }
        }
    }

    /// Takes the result of a step, or of an event when there is no step.
    pub(super) fn conclude(&mut self, step: Option<Step>, result: Result<(), String>) {
        match (step, result) {
            (_, Err(reason)) => self.fault(reason),
            (Some(Step::Disable), Ok(())) => self.state = PluginState::Disabled,
            (Some(Step::Enable | Step::SettingsChanged) | None, Ok(())) => {}
        }
    }

    /// The first fault counts; what a plugin does after it was given up is of no interest.
    pub(super) fn fault(&mut self, reason: String) {
        if matches!(self.state, PluginState::Faulted { .. }) {
            return;
        }
        self.registration = None;
        self.forgiven = false;
        self.state = PluginState::Faulted { reason };
    }
}
