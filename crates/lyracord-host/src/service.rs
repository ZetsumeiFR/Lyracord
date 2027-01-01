//! Lyracord's own threads, and the end of the process.
//!
//! There are two, and a third one for plugins of other authors, because a plugin may hang:
//! `lyracord-plugins` calls plugins, and `lyracord` never does. It writes `status.json`, which then says that the plugin is still starting, and does the last
//! work when the process ends. So a hanging plugin stops neither.

use std::hash::{BuildHasher, RandomState};
use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::thread::{self, Builder, Thread};
use std::time::Duration;

use lyracord_api::{HostError, LogLevel, PluginId};
use lyracord_core::engine::{Engine, Origin, Services, UpdateError};
use lyracord_core::recovery::Stage;
use lyracord_core::settings::SettingsStore;
use lyracord_plugins::jiff;
use lyracord_wasm::PluginServices;

use crate::boot::{Host, host};
use crate::contain::{contain, panics};
use crate::health::{Health, wakeups};
use crate::log::Log;
use crate::plan::State;
use crate::probe::Point;
use crate::{ending, marker, runtime, signals, status, third_party};

/// How much of the time in `ending` the storage may take.
const FLUSH: Duration = Duration::from_secs(1);

/// What the threads tell each other for `status.json`.
#[derive(Clone, Debug, Default)]
pub(crate) struct Shared {
    pub settings: Option<&'static str>,
    pub storage: Option<&'static str>,
    pub third_party: third_party::Report,
    pub is_healthy: bool,
}

static SERVICES: OnceLock<PluginServices> = OnceLock::new();
static LOG: Mutex<Option<Log>> = Mutex::new(None);

/// The engine that events go to, once it runs. In a gate use only what the engine's documentation
/// allows on the interface thread.
pub fn engine() -> Option<&'static Engine> {
    host()?.engine.get()
}

fn update(host: &Host, change: impl FnOnce(&mut Shared)) {
    change(&mut host.shared.lock().unwrap_or_else(PoisonError::into_inner));
}

fn log(text: impl std::fmt::Display) {
    if let Some(log) = LOG.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        log.add("lyracord", text);
    }
}

/// The last step in the constructor. Without a thread, for example when the system allows no more,
/// the hooks still pass every call on to the client.
pub(crate) fn start(host: &'static Host) {
    *LOG.lock().unwrap_or_else(PoisonError::into_inner) = Some(Log::new(host.paths.log()));
    log(format_args!(
        "{} started in Discord {}",
        env!("CARGO_PKG_VERSION"),
        host.client.version
    ));
    for entry in &host.plan.entries {
        if entry.state == State::Off {
            let reason = entry.reason.as_deref().unwrap_or_default();
            log(format_args!("{} is off: {reason}", entry.site));
        }
    }
    runtime::left_out(&host.plan.shared).for_each(log);
    if host.recovery.is_some() {
        update(host, |shared| {
            shared.third_party.problem =
                Some("left out during the recovery. `lyracord launch --normal` ends it".to_owned());
        });
        // Nothing that could fail: one report, and no thread.
        drop(write_out(host, false));
        return;
    }
    update(host, |shared| {
        shared.third_party.problem = Some(third_party::NOT_YET.to_owned());
    });
    let (ask, asked) = sync_channel(1);
    let started = signals::blocked(|| {
        let watcher = Builder::new().name("lyracord".into()).spawn(move || {
            contain(|| watch(host, &ask));
            // Also after a panic: nobody has to wait for this thread any more.
            ending::work_is_done();
        })?;
        let watcher = ending::leave_last_work_to(watcher.thread().clone());
        Builder::new()
            .name("lyracord-plugins".into())
            .spawn(move || contain(|| run_plugins(host, &asked, watcher)))
    });
    if let Err(error) = started {
        log(format_args!("no thread for Lyracord: {}", error.kind()));
        drop(write_out(host, false));
    }
}

/// Looks after everything that needs no plugin.
fn watch(host: &'static Host, ask: &SyncSender<()>) {
    let settings = SettingsStore::new(&host.paths.config);
    let mut revision = None;
    let mut health = Health::new(host.options.healthy_after);
    let mut last_panics = 0;
    loop {
        // The first time in any case, because the plugin thread waits for it.
        let current = Some(settings.revision());
        if revision != current {
            revision = current;
            // When it is full, a request that has not been looked at yet covers this change too.
            let _ = ask.try_send(());
        }
        // Not while the constructor still runs: whatever it waits for, the client is not there yet.
        if host.load_time.get().is_some() && health.observe(host.started.elapsed(), wakeups()) {
            update(host, |shared| shared.is_healthy = true);
            match marker::stage(Stage::Healthy) {
                Ok(()) => host.options.probe.reach(Point::Healthy),
                Err(error) => log(format_args!("the marker was not written: {}", error.kind())),
            }
        }
        runtime::self_test::start_when_ready(host.options.probe);
        let (count, last) = panics();
        if count > last_panics {
            last_panics = count;
            log(format_args!(
                "caught a panic at {}",
                last.unwrap_or_default()
            ));
        }
        // Without the file there is no place to report an error. The next round tries again.
        if let Ok(true) = write_out(host, false) {
            host.options.probe.reach(Point::Reported);
        }
        if let Some(code) = ending::asked() {
            finish(host, code);
            return;
        }
        thread::park_timeout(host.options.tick);
    }
}

/// Saves the log and `status.json`. True when the status changed.
fn write_out(host: &Host, has_ended: bool) -> io::Result<bool> {
    if let Some(log) = LOG.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        for line in SERVICES
            .get()
            .map(PluginServices::take_logs)
            .unwrap_or_default()
        {
            let level = match line.level {
                LogLevel::Error => "error",
                LogLevel::Warn => "warning",
                LogLevel::Info => "info",
                LogLevel::Debug => "debug",
            };
            log.add(line.plugin, format_args!("{level}: {}", line.text));
        }
        // The status matters more, so it is written in any case.
        drop(log.save());
    }
    if let Some(services) = SERVICES.get() {
        let failed = !services.failed_saves().is_empty();
        update(host, |shared| {
            shared.storage = failed.then_some("the storage of a plugin cannot be read or saved");
        });
    }
    status::write(host, has_ended)
}

/// Does everything that calls plugins, and so may hang with one.
fn run_plugins(host: &'static Host, asked: &Receiver<()>, watcher: &'static Thread) {
    let mut plugins = lyracord_plugins::all(
        || Box::new(jiff::ZonedDateTime::now),
        // Keys from the system's random source, mixed anew for each call.
        || Box::new(|| RandomState::new().hash_one(0)),
    );
    plugins.extend(host.options.probe.plugins());
    let ids: Vec<_> = plugins
        .iter()
        .map(|plugin| plugin.manifest().id.clone())
        .collect();
    let engine = match PluginServices::open(&host.paths.plugin_storage(), &ids) {
        Ok(services) => {
            drop(SERVICES.set(services.clone()));
            Engine::new(services)
        }
        Err(error) => {
            log(format_args!("no storage for plugins: {}", error.kind()));
            update(host, |shared| {
                shared.storage = Some("the folder for the plugins' storage cannot be used");
            });
            Engine::new(NoStorage)
        }
    };
    let engine = host.engine.get_or_init(|| engine);
    let active = host
        .plan
        .entries
        .iter()
        .filter(|entry| entry.state == State::Active);
    engine.set_ready_sites(active.map(|entry| entry.site).collect());
    // Before any third-party plugin: the first one with an id keeps it.
    for plugin in plugins {
        if let Err(error) = engine.register(plugin, Origin::BuiltIn) {
            log(format_args!("a built-in plugin was left out: {error}"));
        }
    }
    let (ask_third_party, third_party_asked) = sync_channel(1);
    let started = Builder::new()
        .name("lyracord-third-party".into())
        .spawn(move || {
            let report = |report| {
                update(host, |shared| shared.third_party = report);
                watcher.unpark();
            };
            let services = SERVICES.get();
            contain(|| third_party::run(host, engine, services, &third_party_asked, report));
        });
    if let Err(error) = started {
        log(format_args!(
            "no thread for plugins of other authors: {}",
            error.kind()
        ));
        update(host, |shared| {
            shared.third_party.problem =
                Some("the system allows no more threads. Restart Discord".to_owned());
        });
    }

    let store = SettingsStore::new(&host.paths.config);
    let mut is_busy = false;
    loop {
        let next = if is_busy {
            asked.recv_timeout(host.options.tick)
        } else {
            asked.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        if next == Err(RecvTimeoutError::Disconnected) {
            return;
        }
        is_busy = apply_settings(host, engine, &store);
        // After the settings: what is registered then starts on threads of its own. A request that waits
        // already covers this change too.
        let _ = ask_third_party.try_send(());
        watcher.unpark();
        host.options
            .probe
            .reach(if is_busy { Point::Busy } else { Point::Applied });
    }
}

/// Whether to try again soon. When the files cannot be used, the plugins stay as they are, which at
/// the start means off.
fn apply_settings(host: &Host, engine: &Engine, store: &SettingsStore) -> bool {
    let mut problem = None;
    let applied = engine.update_settings(|| {
        store.load().map(|loaded| {
            problem = loaded.recovery.as_ref().map(|recovery| recovery.summary());
            loaded.settings
        })
    });
    match applied {
        Ok(()) => {}
        Err(UpdateError::Busy) => return true,
        Err(UpdateError::Read(error)) => problem = Some(error.summary()),
    }
    let mut is_new = false;
    update(host, |shared| {
        is_new = shared.settings != problem;
        shared.settings = problem;
    });
    if let (true, Some(problem)) = (is_new, problem) {
        log(problem);
    }
    false
}

/// When the folder for the storage cannot be used, only the plugins that need it lose something.
struct NoStorage;

impl NoStorage {
    fn refuse<T>() -> Result<T, HostError> {
        Err(HostError::Unavailable("plugin storage".into()))
    }
}

impl Services for NoStorage {
    fn log(&self, plugin: &PluginId, _: LogLevel, message: &str) {
        if let Some(log) = LOG.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
            log.add(plugin, message);
        }
    }

    fn storage_get(&self, _: &PluginId, _: &str) -> Result<Option<Vec<u8>>, HostError> {
        Self::refuse()
    }

    fn storage_set(&self, _: &PluginId, _: &str, _: &[u8]) -> Result<(), HostError> {
        Self::refuse()
    }

    fn storage_remove(&self, _: &PluginId, _: &str) -> Result<(), HostError> {
        Self::refuse()
    }
}

/// The last work of this process, on the thread `lyracord`.
fn finish(host: &Host, code: i32) {
    let flushed = SERVICES
        .get()
        .map_or(Ok(()), |services| services.flush(FLUSH));
    if let Err(error) = flushed {
        log(format_args!(
            "the plugins' storage was not saved: {}",
            error.kind()
        ));
    }
    // The launcher notes the end as well.
    drop(marker::ended(code));
    log("ended");
    drop(write_out(host, true));
}
