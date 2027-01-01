//! Plugins of other authors: found in the folder `plugins`, run in the sandbox.
//!
//! They have a thread of their own, `lyracord-third-party`. Opening the sandbox, reading the files and
//! preparing a plugin can each take seconds, and nothing else of Lyracord waits for that. In recovery the
//! thread does not exist, so none of them is even read.
//!
//! Every readable plugin goes to the engine, also one that is off or that nobody has agreed to: the engine
//! starts a plugin only while the settings want it and hold the consent for its very file. So a consent that
//! comes while the client runs takes effect at once. Only a loaded file stays as it is until the next start,
//! because the engine keeps what it has under an id.

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;

use lyracord_api::PluginId;
use lyracord_core::engine::{Engine, Origin, RegisterError};
use lyracord_core::settings::SettingsStore;
use lyracord_wasm::{
    ComponentPlugin, FailureMemory, PluginFiles, PluginServices, Sandbox, SandboxError,
};

use crate::boot::Host;
use crate::signals;

const HELPER: &str = "libexec/lyracord-wasm-compiler";

/// Until the first look. `lyracord plugin enable` knows this text and the one for an empty folder.
pub(crate) const NOT_YET: &str = "they are still being looked for";

/// A plugin, or a folder that should hold one, that the engine does not have.
#[derive(Clone, Debug)]
pub(crate) struct LeftOut {
    /// `None` for a folder whose name is no id. The name is not reported: it can be anything.
    pub id: Option<PluginId>,
    /// For the user, with the next thing to do.
    pub reason: String,
}

/// What `status.json` says beside the plugins of the engine.
#[derive(Clone, Debug, Default)]
pub(crate) struct Report {
    /// Why there are no third-party plugins at all.
    pub problem: Option<String>,
    /// At most [`LISTED`].
    pub left_out: Vec<LeftOut>,
    /// How many more there are.
    pub unlisted: usize,
    /// Loaded from a file that the user has replaced since, with consent for the new one.
    pub replaced: BTreeSet<PluginId>,
}

/// Anything can lie in the folder, and `status.json` is written again and again.
const LISTED: usize = 20;

impl Report {
    fn new(problem: Option<String>, all: impl Iterator<Item = LeftOut>) -> Self {
        let mut report = Self {
            problem,
            ..Self::default()
        };
        for one in all {
            if report.left_out.len() < LISTED {
                report.left_out.push(one);
                continue;
            }
            report.unlisted += 1;
            // What could be a plugin is worth more than what cannot.
            if one.id.is_some()
                && let Some(place) = report.left_out.iter_mut().find(|one| one.id.is_none())
            {
                *place = one;
            }
        }
        report
    }
}

struct Loader<'a> {
    host: &'a Host,
    engine: &'a Engine,
    services: Option<&'a PluginServices>,
    sandbox: Option<Sandbox>,
    /// What the engine has got from here.
    known: BTreeSet<PluginId>,
    starting: Vec<JoinHandle<Result<(), RegisterError>>>,
}

/// Looks for plugins now and again after each message, which comes when the settings changed.
pub(crate) fn run(
    host: &Host,
    engine: &Engine,
    services: Option<&PluginServices>,
    asked: &Receiver<()>,
    report: impl Fn(Report),
) {
    let mut loader = Loader {
        host,
        engine,
        services,
        sandbox: None,
        known: BTreeSet::new(),
        starting: Vec::new(),
    };
    while asked.recv().is_ok() {
        report(loader.look());
    }
}

impl Loader<'_> {
    fn look(&mut self) -> Report {
        let folder = self.host.paths.plugins();
        // Without a plugin there is no sandbox: starting the helper would only cost time.
        let names = match names(&folder) {
            // What is loaded stays loaded, whatever became of its folder.
            Ok(names) if names.is_empty() && self.known.is_empty() => {
                return problem("none is installed".to_owned());
            }
            Ok(names) => names,
            Err(error) => {
                return problem(format!(
                    "the folder for plugins cannot be read: {error}. Check who may open it"
                ));
            }
        };
        if let Err(reason) = self.open() {
            let left_out = names.into_iter().map(|id| LeftOut {
                id,
                reason: reason.clone(),
            });
            return Report::new(Some(reason.clone()), left_out);
        }
        let found = self
            .sandbox
            .as_ref()
            .map(|sandbox| sandbox.discover_others(folder.clone(), self.known.clone()));
        let Some(Ok(found)) = found else {
            return problem("the system allows no more threads. Restart Discord".to_owned());
        };
        let left_out = found.iter().filter_map(|(id, result)| {
            let reason = match result {
                Ok(plugin) => self.register(&plugin).err()?,
                Err(error) => error.with_next_step(),
            };
            Some(LeftOut { id, reason })
        });
        let mut report = Report::new(None, left_out);
        report.replaced = self.replaced(&folder);
        report
    }

    /// The engine only sees that the consent is not for the file it has.
    fn replaced(&self, folder: &Path) -> BTreeSet<PluginId> {
        let Ok(loaded) = SettingsStore::new(&self.host.paths.config).load() else {
            return BTreeSet::new();
        };
        let plugins = self.engine.plugins().into_iter().filter_map(|plugin| {
            let Origin::Component(running) = plugin.origin else {
                return None;
            };
            let id = plugin.manifest.id.clone();
            let agreed = loaded.settings.wasm_sha256(&id)?;
            let is_replaced = agreed != running
                && PluginFiles::open(folder, &id).is_ok_and(|files| files.sha256() == agreed);
            is_replaced.then_some(id)
        });
        plugins.collect()
    }

    /// # Errors
    /// Why there are no third-party plugins, and what to do.
    fn open(&mut self) -> Result<(), String> {
        if self.sandbox.is_some() {
            return Ok(());
        }
        match signals::children_can_be_awaited() {
            Ok(true) => {}
            Ok(false) => {
                return Err(
                    "Discord ignores how child processes end, so none can be compiled. Update Lyracord"
                        .to_owned(),
                );
            }
            Err(error) => {
                return Err(format!(
                    "the signal settings are unknown: {}. Restart Discord",
                    error.kind()
                ));
            }
        }
        // The library is in `lib` of the installation. Never a path from settings or a plugin.
        let helper =
            self.host.library.as_deref().and_then(|library| {
                fs::canonicalize(library.parent()?.parent()?.join(HELPER)).ok()
            });
        let helper = helper
            .ok_or("the compile helper is missing from the installation. Install Lyracord again")?;
        let failures = FailureMemory::new(&self.host.paths.plugin_failures());
        let sandbox = Sandbox::open_remembering(&helper, failures)
            .map_err(|error: SandboxError| error.with_next_step())?;
        self.sandbox = Some(sandbox);
        Ok(())
    }

    /// Gives the plugin to the engine, which starts it on a thread of its own when it may run.
    ///
    /// # Errors
    /// Why the engine does not get it, and what to do.
    fn register(&mut self, plugin: &ComponentPlugin) -> Result<(), String> {
        let id = &plugin.manifest().id;
        let is_taken = lyracord_plugins::is_built_in(id)
            || self
                .engine
                .plugins()
                .iter()
                .any(|one| one.manifest.id == *id);
        if is_taken {
            return Err(
                "its id belongs to a plugin of Lyracord. Tell its author to choose another one"
                    .to_owned(),
            );
        }
        // Before the plugin can run.
        if let Some(services) = self.services {
            services.add(id);
        }
        loop {
            self.starting.retain(|one| !one.is_finished());
            match plugin.register(self.engine) {
                Ok(started) => {
                    self.starting.push(started);
                    self.known.insert(id.clone());
                    return Ok(());
                }
                // Only so many start at once. One that is done makes room.
                Err(error)
                    if error.kind() == ErrorKind::WouldBlock && !self.starting.is_empty() =>
                {
                    drop(self.starting.remove(0).join());
                }
                Err(_) => {
                    return Err("the system allows no more threads. Restart Discord".to_owned());
                }
            }
        }
    }
}

fn problem(problem: String) -> Report {
    Report::new(Some(problem), std::iter::empty())
}

/// The entries of the folder by id. Empty without the folder.
fn names(folder: &Path) -> Result<Vec<Option<PluginId>>, ErrorKind> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error.kind()),
    };
    let ids = entries.map(|entry| {
        let name = entry.map_err(|error| error.kind())?.file_name();
        Ok(name.to_str().and_then(|name| name.parse().ok()))
    });
    ids.collect()
}
