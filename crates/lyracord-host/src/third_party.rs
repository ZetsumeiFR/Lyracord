//! The sandbox for plugins of other authors, and its compile helper.

use std::fs;
use std::sync::OnceLock;

use lyracord_wasm::Sandbox;

use crate::boot::Host;
use crate::signals;

const HELPER: &str = "libexec/lyracord-wasm-compiler";

/// One for the whole process: it counts the plugins that run.
static SANDBOX: OnceLock<Sandbox> = OnceLock::new();

/// Opens the sandbox when there is a third-party plugin; otherwise its clock would only cost time.
/// Everything else works without it.
///
/// # Errors
/// Why there are no third-party plugins, for the user.
pub(crate) fn open(host: &Host) -> Result<(), String> {
    let is_installed = fs::read_dir(host.paths.plugins())
        .is_ok_and(|mut folders| folders.any(|folder| folder.is_ok()));
    if !is_installed {
        return Err("none is installed".to_owned());
    }
    match signals::children_can_be_awaited() {
        Ok(true) => {}
        Ok(false) => {
            return Err(
                "Discord ignores how child processes end, so none can be compiled".to_owned(),
            );
        }
        Err(error) => return Err(format!("the signal settings are unknown: {}", error.kind())),
    }
    // The library is in `lib` of the installation. Never a path from settings or a plugin.
    let helper = host
        .library
        .as_deref()
        .and_then(|library| fs::canonicalize(library.parent()?.parent()?.join(HELPER)).ok());
    let helper = helper.ok_or("the compile helper is missing from the installation")?;
    let sandbox = Sandbox::open(&helper).map_err(|error| error.to_string())?;
    SANDBOX
        .set(sandbox)
        .map_err(|_| "the sandbox was opened twice".to_owned())
}
