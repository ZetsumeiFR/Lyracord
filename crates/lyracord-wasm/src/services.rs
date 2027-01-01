//! A bounded in-memory view per known ID. Only the writer touches disk after startup.
mod disk;
#[cfg(test)]
mod tests;
use rustix::fs::{Mode, OFlags};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use lyracord_api::{HostError, LogLevel, PluginId};
use lyracord_core::engine::Services;

const QUOTA: usize = 1024 * 1024;
const KEY_LIMIT: usize = 1024;
const LOG_QUEUE: usize = 64;

type Values = BTreeMap<String, Vec<u8>>;

struct Account {
    values: Arc<Values>,
    bytes: usize,
    lines: VecDeque<Instant>,
    queued: bool,
}

pub struct LogLine {
    pub plugin: PluginId,
    pub level: LogLevel,
    pub text: String,
}

#[derive(Default)]
struct State {
    accounts: BTreeMap<PluginId, Account>,
    queued: VecDeque<PluginId>,
    saving: bool,
    failures: BTreeSet<PluginId>,
    stopped: bool,
    logs: VecDeque<LogLine>,
    drops: u64,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `flush` is for clean host shutdown only, never for a guest callback.
#[derive(Clone)]
pub struct PluginServices(Arc<Owner>);

struct Owner(Arc<Shared>, File);

impl std::ops::Deref for Owner {
    type Target = Shared;
    fn deref(&self) -> &Shared {
        &self.0
    }
}

impl PluginServices {
    /// Load all accounts off the UI thread, before registering the engine.
    pub fn open<'a>(dir: &Path, ids: impl IntoIterator<Item = &'a PluginId>) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        let dir = dir.to_owned();
        let directory = File::from(rustix::fs::open(
            &dir,
            OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::RDONLY | OFlags::CLOEXEC,
            Mode::empty(),
        )?);
        disk::remove_unfinished(&dir);
        let shared = Arc::new(Shared::default());
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("lyracord-storage".into())
            .spawn(move || {
                write_pending(&worker, |id, values| disk::save(&dir, id, values));
            })?;
        let services = Self(Arc::new(Owner(shared, directory)));
        for id in ids {
            services.add(id);
        }
        Ok(services)
    }

    /// Loads the account of a plugin that was found later. One that is known stays as it is.
    pub fn add(&self, id: &PluginId) {
        if self.0.lock().accounts.contains_key(id) {
            return;
        }
        let loaded = disk::preload(&self.0.1, id);
        let mut state = self.0.lock();
        match loaded {
            Ok(account) => {
                state.accounts.entry(id.clone()).or_insert(account);
                state.failures.remove(id);
            }
            Err(_) => {
                state.failures.insert(id.clone());
            }
        }
    }

    pub fn flush(&self, timeout: Duration) -> io::Result<()> {
        let mut state = self.0.lock();
        for id in state.failures.clone() {
            if let Some(account) = state.accounts.get_mut(&id)
                && !account.queued
            {
                account.queued = true;
                state.queued.push_back(id);
            }
        }
        self.0.changed.notify_all();
        let (state, _) = self
            .0
            .changed
            .wait_timeout_while(state, timeout, |s| s.saving || !s.queued.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        if state.saving || !state.queued.is_empty() {
            Err(io::ErrorKind::TimedOut.into())
        } else if !state.failures.is_empty() {
            Err(io::Error::other("plugin storage save failed"))
        } else {
            Ok(())
        }
    }

    pub fn failed_saves(&self) -> BTreeSet<PluginId> {
        self.0.lock().failures.clone()
    }
    pub fn take_logs(&self) -> Vec<LogLine> {
        self.0.lock().logs.drain(..).collect()
    }
    pub fn dropped_logs(&self) -> u64 {
        self.0.lock().drops
    }

    fn change(&self, id: &PluginId, key: &str, value: Option<&[u8]>) -> Result<(), HostError> {
        let mut state = self.0.lock();
        let account = state.accounts.get_mut(id).ok_or_else(unknown)?;
        let previous = account.values.get(key);
        let old = previous.map_or(0, |v| v.len() + key.len());
        let bytes = account.bytes - old + value.map_or(0, |v| key.len().saturating_add(v.len()));
        if bytes > QUOTA
            || (value.is_some() && previous.is_none() && account.values.len() == KEY_LIMIT)
        {
            return Err(HostError::LimitExceeded("plugin storage".into()));
        }
        let values = Arc::make_mut(&mut account.values);
        match value {
            Some(v) => {
                values.insert(key.to_owned(), v.to_vec());
            }
            None => {
                values.remove(key);
            }
        }
        account.bytes = bytes;
        if !account.queued {
            account.queued = true;
            state.queued.push_back(id.clone());
        }
        self.0.changed.notify_all();
        Ok(())
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        self.0.lock().stopped = true;
        self.0.changed.notify_all();
    }
}

fn unknown() -> HostError {
    HostError::Unavailable("unknown storage account".into())
}

fn write_pending(shared: &Shared, save: impl Fn(&PluginId, &Values) -> io::Result<()>) {
    loop {
        let mut state = shared
            .changed
            .wait_while(shared.lock(), |s| s.queued.is_empty() && !s.stopped)
            .unwrap_or_else(PoisonError::into_inner);
        let Some(id) = state.queued.pop_front() else {
            return;
        };
        let Some(account) = state.accounts.get_mut(&id) else {
            continue;
        };
        account.queued = false;
        let values = Arc::clone(&account.values);
        state.saving = true;
        drop(state);
        let result = save(&id, &values);
        let mut state = shared.lock();
        state.saving = false;
        if result.is_err() {
            state.failures.insert(id);
        } else {
            state.failures.remove(&id);
        }
        shared.changed.notify_all();
    }
}

impl Services for PluginServices {
    fn log(&self, id: &PluginId, level: LogLevel, message: &str) {
        let mut state = self.0.lock();
        let now = Instant::now();
        let full = state.logs.len() == LOG_QUEUE;
        let Some(account) = state.accounts.get_mut(id) else {
            return;
        };
        while account
            .lines
            .front()
            .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(1))
        {
            account.lines.pop_front();
        }
        if full || account.lines.len() == 10 {
            state.drops = state.drops.saturating_add(1);
            return;
        }
        account.lines.push_back(now);
        let text = message
            .chars()
            .take(200)
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect();
        state.logs.push_back(LogLine {
            plugin: id.clone(),
            level,
            text,
        });
    }
    fn storage_get(&self, id: &PluginId, key: &str) -> Result<Option<Vec<u8>>, HostError> {
        Ok(self
            .0
            .lock()
            .accounts
            .get(id)
            .ok_or_else(unknown)?
            .values
            .get(key)
            .cloned())
    }
    fn storage_set(&self, id: &PluginId, key: &str, value: &[u8]) -> Result<(), HostError> {
        self.change(id, key, Some(value))
    }
    fn storage_remove(&self, id: &PluginId, key: &str) -> Result<(), HostError> {
        self.change(id, key, None)
    }
}
