mod concurrency;
pub(super) mod deadline;
mod dispatch;
mod faults;
mod lifecycle;
mod nesting;
mod orders;
mod privacy;
mod probe;
mod switching;
mod withdrawal;
mod withdrawn_access;
mod witness;

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use lyracord_api::{
    ChannelId, Host, HostError, LogLevel, Manifest, MessageKind, MessageSend, Permission, Plugin,
    PluginError, PluginId, SettingKey, SiteId, Typing, UploadName, Verdict,
};
use tempfile::TempDir;

use probe::Probe;

use super::{Engine, Origin, Outcome, PluginState, Services};
use crate::settings::{SettingsEdit, SettingsStore};

/// Only ends a test that would otherwise hang; no test passes by waiting.
const HANG: Duration = Duration::from_secs(20);

/// Stands for private text that must never reach a reason.
const SECRET: &str = "secret words";

/// What happened, in order.
#[derive(Clone, Default)]
struct Journal(Arc<Mutex<Vec<String>>>);

impl Journal {
    fn add(&self, line: impl Into<String>) {
        self.0.lock().expect("journal").push(line.into());
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut self.0.lock().expect("journal"))
    }
}

/// Runs once, inside the next read.
type OnRead = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

/// Storage that holds one value for everybody, and calls back when it is read.
#[derive(Default)]
struct Memory {
    value: Mutex<Option<Vec<u8>>>,
    on_read: OnRead,
    /// Every log line that reached the host.
    lines: Journal,
}

impl Services for Memory {
    fn log(&self, plugin: &PluginId, level: LogLevel, message: &str) {
        self.lines.add(format!("{plugin} {level:?}: {message}"));
    }

    fn storage_get(&self, _plugin: &PluginId, _key: &str) -> Result<Option<Vec<u8>>, HostError> {
        let hook = self.on_read.lock().expect("hook").take();
        if let Some(hook) = hook {
            hook();
        }
        Ok(self.value.lock().expect("value").clone())
    }

    fn storage_set(&self, _plugin: &PluginId, _key: &str, value: &[u8]) -> Result<(), HostError> {
        *self.value.lock().expect("value") = Some(value.to_vec());
        Ok(())
    }

    fn storage_remove(&self, _plugin: &PluginId, _key: &str) -> Result<(), HostError> {
        *self.value.lock().expect("value") = None;
        Ok(())
    }
}

/// An engine with every site ready, and the settings file its caller reads.
struct Bench {
    engine: Engine,
    store: SettingsStore,
    _folder: TempDir,
}

impl Bench {
    fn new() -> Self {
        Self::with(Memory::default())
    }

    fn with(services: Memory) -> Self {
        // Longer than HANG, so that no test passes because a wait was given up.
        Self::on(Engine::new(services), HANG * 100)
    }

    fn waiting_at_most(longest_wait: Duration) -> Self {
        Self::on(Engine::new(Memory::default()), longest_wait)
    }

    fn on(mut engine: Engine, longest_wait: Duration) -> Self {
        Arc::get_mut(&mut engine.shared)
            .expect("a new engine")
            .longest_wait = longest_wait;
        let folder = TempDir::new().expect("a temporary folder");
        engine.set_ready_sites(SiteId::ALL.into());
        Self {
            engine,
            store: SettingsStore::new(folder.path()),
            _folder: folder,
        }
    }

    fn change(&self, change: impl FnOnce(&mut SettingsEdit<'_>)) {
        self.engine
            .update_settings(|| {
                self.store
                    .update(|edit| {
                        change(edit);
                        Ok(())
                    })
                    .map(|loaded| loaded.settings)
            })
            .expect("saved");
    }

    fn want(&self, id: &str, wanted: bool) {
        self.change(|edit| edit.set_wanted(&plugin_id(id), wanted));
    }

    fn add(&self, probe: Probe, origin: Origin) {
        self.engine
            .register(Box::new(probe), origin)
            .expect("registered");
    }

    /// Registers a built-in plugin and turns it on.
    fn start(&self, probe: Probe) {
        let id = probe.manifest.id.clone();
        self.add(probe, Origin::BuiltIn);
        self.want(id.as_str(), true);
    }

    /// Registers a third-party plugin, agrees to everything and turns it on.
    fn start_guest(&self, probe: Probe) {
        let id = probe.manifest.id.clone();
        self.add(probe, Origin::ThirdParty);
        self.change(|edit| {
            edit.set_wanted(&id, true);
            edit.grant(&id, &Permission::ALL.into());
        });
    }

    fn state(&self, id: &str) -> PluginState {
        state_in(&self.engine, id)
    }

    fn send(&self, text: &str) -> Option<String> {
        text_of(self.engine.deliver(message(text)))
    }
}

fn state_in(engine: &Engine, id: &str) -> PluginState {
    engine
        .plugins()
        .into_iter()
        .find(|one| one.manifest.id == plugin_id(id))
        .expect("a registered plugin")
        .state
}

fn plugin_id(id: &str) -> PluginId {
    id.parse().expect("a valid id")
}

fn speed() -> SettingKey {
    "speed".parse().expect("a valid key")
}

fn message(text: &str) -> MessageSend {
    MessageSend {
        channel: ChannelId(1),
        kind: MessageKind::New,
        text: text.to_owned(),
    }
}

/// `None` when the message was blocked.
fn text_of(outcome: Outcome<MessageSend>) -> Option<String> {
    match outcome {
        Outcome::Continue(event) => Some(event.text),
        Outcome::Blocked => None,
    }
}

fn faulted(reason: &str) -> PluginState {
    PluginState::Faulted {
        reason: reason.to_owned(),
    }
}

fn unavailable(reason: &str) -> PluginState {
    PluginState::Unavailable {
        reason: reason.to_owned(),
    }
}

/// Makes a callback stop and wait: the test sees it arrive, then lets it go on.
fn gate() -> (Gate, Sender<()>, Receiver<()>) {
    let (arrive, arrived) = channel();
    let (go, wait) = channel();
    (Gate { arrive, wait }, go, arrived)
}

struct Gate {
    arrive: Sender<()>,
    wait: Receiver<()>,
}

impl Gate {
    fn pass(&self) {
        self.arrive.send(()).expect("the test listens");
        self.wait.recv_timeout(HANG).expect("the test lets go");
    }
}

/// Runs `work` on a thread of its own and hands over what it returns.
fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (done, result) = channel();
    thread::spawn(move || done.send(work()));
    result
}

/// A plugin that stops at the gate in every message and then answers.
fn gated(id: &str, gate: Gate, answer: fn() -> Result<Verdict<String>, PluginError>) -> Probe {
    Probe::new(id).on_message(move |_, _| {
        gate.pass();
        answer()
    })
}

fn late() -> Result<Verdict<String>, PluginError> {
    Ok(Verdict::Replace("late".to_owned()))
}

fn send_aside(bench: &Bench, text: &'static str) -> Receiver<Option<String>> {
    let engine = bench.engine.clone();
    aside(move || text_of(engine.deliver(message(text))))
}

fn needs_storage(manifest: &mut Manifest) {
    manifest.permissions.insert(Permission::Storage);
}
