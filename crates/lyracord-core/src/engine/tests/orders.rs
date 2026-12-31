//! Every order in which switches, answers and failures can reach one plugin, up to a length.

use super::super::lifecycle::{Lifecycle, PluginState, Registration, Step, Wish};

const LENGTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Action {
    Want,
    Block,
    Unwant,
    ChangeSettings,
    StartEvent,
    /// The caller gives the running event up and faults the plugin.
    GiveUp,
    Answer,
    Fail,
}

const ACTIONS: [Action; 8] = [
    Action::Want,
    Action::Block,
    Action::Unwant,
    Action::ChangeSettings,
    Action::StartEvent,
    Action::GiveUp,
    Action::Answer,
    Action::Fail,
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Call {
    Step(Step),
    Event {
        registration: Registration,
        /// Nothing happened since that makes the answer count no more.
        counts: bool,
        given_up: bool,
    },
}

/// The machine under test beside what an onlooker knows.
#[derive(Clone)]
struct World {
    life: Lifecycle,
    call: Option<Call>,
    wish: Action,
    /// Started, and neither stopped nor failed since.
    started: bool,
    failed: bool,
    unread_settings: bool,
    last_registration: Option<Registration>,
    /// Started since the last registration was seen.
    started_anew: bool,
}

impl World {
    fn new() -> Self {
        Self {
            life: Lifecycle::new(),
            call: None,
            wish: Action::Unwant,
            started: false,
            failed: false,
            unread_settings: false,
            last_registration: None,
            started_anew: false,
        }
    }

    /// `false` when the action makes no sense now.
    fn act(&mut self, action: Action) -> bool {
        match (action, self.call) {
            (Action::Want | Action::Block | Action::Unwant, _) => self.switch(action),
            (Action::ChangeSettings, _) => {
                self.unread_settings = true;
                self.life.settings_changed();
            }
            (Action::StartEvent, None) => {
                let Some(registration) = self.life.registration() else {
                    return false;
                };
                self.call = Some(Call::Event {
                    registration,
                    counts: true,
                    given_up: false,
                });
            }
            (
                Action::GiveUp,
                Some(Call::Event {
                    registration,
                    counts: true,
                    ..
                }),
            ) => {
                self.life.fault("late".to_owned());
                self.started = false;
                self.failed = true;
                self.call = Some(Call::Event {
                    registration,
                    counts: false,
                    given_up: true,
                });
            }
            (Action::Answer | Action::Fail, Some(call)) => {
                self.finish(call, action == Action::Answer);
            }
            (Action::StartEvent, Some(_)) | (Action::GiveUp | Action::Answer | Action::Fail, _) => {
                return false;
            }
        }
        if self.call.is_none() {
            self.settle();
        }
        true
    }

    fn switch(&mut self, wish: Action) {
        self.life.set_wish(match wish {
            Action::Want => Wish::On,
            Action::Block => Wish::Blocked("site".to_owned()),
            _ => Wish::Off,
        });
        if (wish == Action::Unwant) != (self.wish == Action::Unwant) {
            self.failed = false;
        }
        if let Some(Call::Event { counts, .. }) = &mut self.call
            && wish != Action::Want
        {
            *counts = false;
        }
        self.wish = wish;
    }

    fn finish(&mut self, call: Call, good: bool) {
        self.call = None;
        if let Call::Event {
            registration,
            counts,
            ..
        } = call
        {
            assert_eq!(self.life.registration() == Some(registration), counts);
        }
        let step = match call {
            Call::Step(step) => Some(step),
            Call::Event { .. } => None,
        };
        if good {
            self.life.conclude(step, Ok(()));
            match step {
                Some(Step::Enable) => self.started = true,
                Some(Step::Disable) => self.started = false,
                Some(Step::SettingsChanged) | None => {}
            }
        } else {
            self.life.conclude(step, Err("bad".to_owned()));
            if !matches!(call, Call::Event { given_up: true, .. }) {
                self.started = false;
                self.failed = true;
            }
        }
    }

    fn settle(&mut self) {
        let Some(step) = self.life.next() else {
            return;
        };
        match step {
            Step::Enable => {
                assert!(!self.started, "started twice");
                self.started_anew = true;
            }
            Step::Disable | Step::SettingsChanged => assert!(self.started, "not started"),
        }
        if step != Step::Disable {
            self.unread_settings = false;
        }
        self.call = Some(Call::Step(step));
    }

    fn check(&mut self) {
        let registration = self.life.registration();
        if registration.is_some() {
            if std::mem::take(&mut self.started_anew) {
                assert_ne!(registration, self.last_registration, "used twice");
            }
            self.last_registration = registration;
        }
        let state = self.life.state();
        assert_eq!(registration.is_some(), *state == PluginState::Enabled);
        if self.call.is_some() {
            return;
        }
        match state {
            PluginState::Faulted { .. } => assert!(self.failed, "faulted without a failure"),
            _ if self.failed => panic!("the failure is not shown"),
            PluginState::Disabled => assert_eq!(self.wish, Action::Unwant),
            PluginState::Unavailable { .. } => assert_eq!(self.wish, Action::Block),
            PluginState::Enabled => {
                assert_eq!(self.wish, Action::Want);
                assert!(!self.unread_settings, "a change was not announced");
            }
            PluginState::Enabling | PluginState::Disabling => panic!("stuck in {state:?}"),
        }
    }
}

/// Returns the number of orders tried.
fn explore(world: &World, past: &mut Vec<Action>) -> usize {
    if past.len() == LENGTH {
        return 1;
    }
    let mut orders = 0;
    for action in ACTIONS {
        let mut next = world.clone();
        past.push(action);
        let tried = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let possible = next.act(action);
            next.check();
            possible
        }));
        match tried {
            Ok(true) => orders += explore(&next, past),
            Ok(false) => {}
            Err(_) => panic!("this order breaks a rule: {past:?}"),
        }
        past.pop();
    }
    orders
}

#[test]
fn every_order_of_switches_and_answers_ends_where_the_user_wants() {
    let orders = explore(&World::new(), &mut Vec::new());
    assert!(orders > 100_000, "only {orders} orders were possible");
}
