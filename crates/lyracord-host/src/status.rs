//! `status.json`: what Lyracord does in the running client, for `lyracord doctor` and for tests.
//!
//! It holds names, versions, counters and reasons that were written for it, and nothing about the
//! user: no path, no setting, no event. The process id tells whether the client still runs.

use std::borrow::Cow;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use std::{io, process};

use lyracord_api::PluginId;
use lyracord_core::engine::{Origin, PluginInfo, PluginState};
use lyracord_core::files;
use lyracord_locate::Subject;
use lyracord_plugins::jiff;
use lyracord_wasm::{clean, failure_with_next_step, hexadecimal};
use serde::Serialize;

use crate::boot::Host;
use crate::contain;
use crate::plan::{Searched, State};
use crate::runtime::self_test;
use crate::third_party::{LeftOut, Report};

const SCHEMA_VERSION: u32 = 1;

const REPLACED: &str =
    "an earlier file of this plugin is loaded. Restart Discord to use the one that you agreed to";

/// The content that is in the file.
static WRITTEN: Mutex<Vec<u8>> = Mutex::new(Vec::new());

#[derive(Serialize)]
struct Status<'a> {
    schema_version: u32,
    pid: u32,
    /// `running` or `ended`. After a crash it still says `running`.
    state: &'static str,
    started_at: String,
    lyracord: Lyracord,
    phoenix: Phoenix<'a>,
    /// Why there are no hooks and no third-party plugins.
    recovery: Option<String>,
    healthy: bool,
    start: Start,
    sites: Vec<Site<'a>>,
    shared: Vec<Shared<'a>>,
    plugins: Vec<Plugin<'a>>,
    /// What is wrong with the settings files.
    settings: Option<&'a str>,
    /// What is wrong with the plugins' storage.
    storage: Option<&'a str>,
    /// Why there are no third-party plugins.
    third_party: Option<&'a str>,
    /// How many entries of their folder are left out of `plugins`.
    third_party_unlisted: usize,
    panics: Panics,
    /// Only when a test asked for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    self_test: Option<self_test::Report>,
}

#[derive(Serialize)]
struct Lyracord {
    version: &'static str,
    /// The library was built for tests.
    test_switches: bool,
}

#[derive(Serialize)]
struct Phoenix<'a> {
    version: &'a str,
    package_sha256: &'a str,
    build_id: Option<&'a str>,
}

/// What the client's start had to wait for, in milliseconds.
#[derive(Serialize)]
struct Start {
    /// Threads of the client when the hooks were installed.
    threads: Option<usize>,
    image_ms: f64,
    search_ms: f64,
    install_ms: f64,
    total_ms: Option<f64>,
    /// Whether something was searched here that the cache should have known.
    searched: Searched,
}

#[derive(Serialize)]
struct Site<'a> {
    site: &'static str,
    state: State,
    reason: Option<&'a str>,
    hits: u64,
}

/// Something that several sites need.
#[derive(Serialize)]
struct Shared<'a> {
    name: &'static str,
    state: State,
    reason: Option<&'a str>,
}

#[derive(Serialize)]
struct Plugin<'a> {
    /// Missing for a folder whose name is no id.
    id: Option<&'a str>,
    version: Option<String>,
    origin: &'static str,
    /// Of the file that is loaded, for a third-party plugin. Consent is given for it.
    sha256: Option<String>,
    state: &'static str,
    reason: Option<Cow<'a, str>>,
}

#[derive(Serialize)]
struct Panics {
    count: u64,
    /// File and line of the last one.
    last: Option<String>,
}

impl<'a> Plugin<'a> {
    fn new(info: &'a PluginInfo, third_party: &Report) -> Self {
        let (state, reason) = match &info.state {
            PluginState::Disabled => ("disabled", None),
            PluginState::Enabling => ("enabling", None),
            PluginState::Enabled => ("enabled", None),
            PluginState::Disabling => ("disabling", None),
            PluginState::Unavailable { .. } if third_party.replaced.contains(&info.manifest.id) => {
                ("unavailable", Some(REPLACED.into()))
            }
            PluginState::Unavailable { reason } => ("unavailable", Some(reason.into())),
            PluginState::Faulted { reason } if info.origin == Origin::BuiltIn => {
                ("faulted", Some(reason.into()))
            }
            PluginState::Faulted { reason } => {
                // The words are ours. Should a plugin's ever get among them, they stay one line.
                let reason = clean(&failure_with_next_step(reason));
                ("faulted", Some(reason.into()))
            }
        };
        Self {
            id: Some(info.manifest.id.as_str()),
            version: Some(info.manifest.version.to_string()),
            origin: match info.origin {
                Origin::BuiltIn => "built-in",
                Origin::ThirdParty | Origin::Component(_) => "third-party",
            },
            sha256: match &info.origin {
                Origin::Component(sha256) => Some(hexadecimal(sha256)),
                Origin::BuiltIn | Origin::ThirdParty => None,
            },
            state,
            reason,
        }
    }

    fn left_out(plugin: &'a LeftOut) -> Self {
        Self {
            id: plugin.id.as_ref().map(PluginId::as_str),
            version: None,
            origin: "third-party",
            sha256: None,
            state: "unavailable",
            reason: Some(clean(&plugin.reason).into()),
        }
    }
}

fn milliseconds(time: Duration) -> f64 {
    (time.as_secs_f64() * 1e6).round() / 1e3
}

/// Writes the file when something changed. True when it did.
///
/// # Errors
/// When the file cannot be written.
pub(crate) fn write(host: &Host, has_ended: bool) -> io::Result<bool> {
    let mut written = WRITTEN.lock().unwrap_or_else(PoisonError::into_inner);
    let content = render(host, has_ended)?;
    if *written == content {
        return Ok(false);
    }
    files::replace(&host.paths.status(), &content)?;
    *written = content;
    Ok(true)
}

fn render(host: &Host, has_ended: bool) -> io::Result<Vec<u8>> {
    let plugins = host.engine.get().map(|engine| engine.plugins());
    let plugins = plugins.unwrap_or_default();
    let shared = host
        .shared
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    let (count, last) = contain::panics();
    let sites = host.plan.entries.iter().zip(host.options.sites);
    let status = Status {
        schema_version: SCHEMA_VERSION,
        pid: process::id(),
        state: if has_ended { "ended" } else { "running" },
        started_at: jiff::Timestamp::try_from(host.started_at)
            .map(|time| format!("{time:.0}"))
            .unwrap_or_default(),
        lyracord: Lyracord {
            version: env!("CARGO_PKG_VERSION"),
            test_switches: host.options.probe.is_test(),
        },
        phoenix: Phoenix {
            version: &host.client.version,
            package_sha256: &host.client.package,
            build_id: host.plan.build_id.as_deref(),
        },
        recovery: host.recovery.map(|reason| reason.to_string()),
        healthy: shared.is_healthy,
        start: Start {
            threads: host.threads,
            image_ms: milliseconds(host.plan.image_time),
            search_ms: milliseconds(host.plan.search_time),
            install_ms: milliseconds(host.plan.install_time),
            total_ms: host.load_time.get().copied().map(milliseconds),
            searched: host.plan.has_searched,
        },
        sites: sites
            .map(|(entry, site)| {
                let failure = site.gate().failure();
                Site {
                    site: entry.site.as_str(),
                    state: if failure.is_some() {
                        State::Off
                    } else {
                        entry.state
                    },
                    reason: failure.or(entry.reason.as_deref()),
                    hits: site.gate().hits(),
                }
            })
            .collect(),
        shared: host
            .plan
            .shared
            .iter()
            .map(|entry| Shared {
                name: entry.site.name(),
                state: entry.state,
                reason: entry.reason.as_deref(),
            })
            .collect(),
        plugins: plugins
            .iter()
            .map(|info| Plugin::new(info, &shared.third_party))
            .chain(shared.third_party.left_out.iter().map(Plugin::left_out))
            .collect(),
        settings: shared.settings,
        storage: shared.storage,
        third_party: shared.third_party.problem.as_deref(),
        third_party_unlisted: shared.third_party.unlisted,
        panics: Panics { count, last },
        self_test: self_test::report(),
    };
    let mut content = serde_json::to_vec_pretty(&status)?;
    content.push(b'\n');
    Ok(content)
}
