//! What becomes of a change in the client that runs now.

use std::fs;

use lyracord_api::PluginId;
use lyracord_core::paths::Paths;
use lyracord_core::recovery::launched_client;
use lyracord_wasm::hexadecimal;
use rustix::process::{Pid, test_kill_process};
use serde::Deserialize;

/// What is used here of `status.json`, which the client writes every few seconds.
#[derive(Deserialize)]
struct Status {
    pid: i32,
    state: String,
    recovery: Option<String>,
    third_party: Option<String>,
    plugins: Vec<Plugin>,
}

#[derive(Deserialize)]
struct Plugin {
    id: Option<String>,
    sha256: Option<String>,
    state: String,
}

/// `None` when no client runs. After a crash the file still says that one does, so the process counts.
fn status(paths: &Paths) -> Option<Status> {
    let status: Status = serde_json::from_slice(&fs::read(paths.status()).ok()?).ok()?;
    (status.state == "running" && exists(status.pid)).then_some(status)
}

fn exists(pid: i32) -> bool {
    Pid::from_raw(pid).is_some_and(|pid| test_kill_process(pid).is_ok())
}

/// A client without a status was started without the library: in recovery, with `--vanilla`, or because the
/// library cannot be used.
fn is_without_lyracord(paths: &Paths) -> bool {
    !paths.status().exists()
        && launched_client(&paths.data)
            .and_then(|(pid, _)| i32::try_from(pid).ok())
            .is_some_and(exists)
}

pub fn is_there(paths: &Paths) -> bool {
    status(paths).is_some()
}

/// When a third-party plugin that was just turned on starts.
pub fn start_of(paths: &Paths, id: &PluginId, sha256: &[u8; 32]) -> String {
    const SOON: &str = "The running Discord starts it within a few seconds.";
    const WITHOUT: &str = "Discord runs without plugins now, for example in recovery. Quit it and \
                           run: lyracord launch --normal";
    let Some(status) = status(paths) else {
        let start = if is_without_lyracord(paths) {
            WITHOUT
        } else {
            "It starts with Discord."
        };
        return start.to_owned();
    };
    if status.recovery.is_some() {
        return WITHOUT.to_owned();
    }
    // By its hash, so that a plugin of Lyracord with the same id does not count.
    let loaded = status.plugins.iter().find_map(|plugin| {
        let is_it = plugin.id.as_deref() == Some(id.as_str());
        Some((plugin.sha256.as_deref().filter(|_| is_it)?, plugin))
    });
    match (loaded, status.third_party.as_deref()) {
        (Some((loaded, _)), _) if loaded != hexadecimal(sha256) => {
            "The running Discord has an earlier file of it. Restart Discord to use this one."
                .to_owned()
        }
        (Some((_, plugin)), _) if plugin.state == "faulted" => {
            "It failed in the running Discord. Restart Discord, or turn it off and, after a few seconds, \
             on again."
                .to_owned()
        }
        (Some(_), _) | (None, None | Some("none is installed" | "they are still being looked for")) => SOON.to_owned(),
        (None, Some(problem)) => {
            format!("It cannot start in the running Discord: {problem}.")
        }
    }
}
