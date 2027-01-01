//! `lyracord plugin check`: everything that can be wrong with a plugin, from the cheapest
//! question to a trial in the sandbox that the client uses.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use lyracord_api::Permission;
use lyracord_wasm::{RAN_TOO_LONG, Sandbox, SandboxError, built_helper, clean, quoted};
use wit_component::DecodedWasm;

use super::project::{Project, explain};
use super::trial::{self, LINE, Trial};
use super::{build, page};

/// A busy computer can make one run late. A plugin that is slow itself is late every time.
const TRIES: usize = 3;

pub fn run(folder: &Path) -> Result<()> {
    let project = Project::open(folder)?;
    let manifest = &project.manifest;
    print!(
        "{}{}{}",
        page::foreign("  Id       ", &quoted(manifest.id.as_str(), 64)),
        page::foreign("  Version  ", &quoted(&manifest.version.to_string(), 60)),
        page::own("  Needs    ", &names(&manifest.permissions))
    );
    let source = if project.has_source() {
        Some(build::compile(&project)?)
    } else {
        None
    };
    let built = match fs::read(project.component()) {
        Ok(built) => Some(built),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).context("cannot read plugin.wasm"),
    };
    // What the source needs is more useful to hear than that its build is old.
    if let Some(newest) = source.as_ref().or(built.as_ref()) {
        require_storage_permission(newest, &manifest.permissions)?;
    }
    match (&built, &source) {
        (None, _) => bail!("there is no plugin.wasm. Run: lyracord plugin build"),
        (Some(built), Some(source)) if built != source => bail!(
            "plugin.wasm is not the build of this source and plugin.toml. \
             Run: lyracord plugin build"
        ),
        _ => {}
    }

    let helper = helper()?;
    let sandbox = Sandbox::open(&helper).with_context(|| {
        format!(
            "cannot use {}, which belongs to this lyracord. Install Lyracord again, or build it \
             again in its checkout",
            helper.display()
        )
    })?;
    let candidate = sandbox.candidate(&project.folder).map_err(explain)?;
    let mut result = trial::run(&candidate)?;
    for _ in 1..TRIES {
        if !result
            .fault
            .as_ref()
            .is_some_and(|reason| reason.contains(RAN_TOO_LONG))
        {
            break;
        }
        result = trial::run(&candidate)?;
    }
    report(&result)?;
    println!(
        "To install it, put plugin.toml and plugin.wasm into a folder named {}.",
        manifest.id
    );
    if source.is_none() {
        println!(
            "Note: without the source, check cannot see an event method that lacks its \
             permission. Lyracord never calls such a method."
        );
    }
    Ok(())
}

fn names(permissions: &BTreeSet<Permission>) -> String {
    if permissions.is_empty() {
        return "none".to_owned();
    }
    let names: Vec<_> = permissions.iter().map(|one| one.as_str()).collect();
    names.join(", ")
}

/// Storage refuses a plugin without the permission, which a trial would only show when the
/// plugin tells. The imports of the component tell it always.
fn require_storage_permission(component: &[u8], declared: &BTreeSet<Permission>) -> Result<()> {
    if declared.contains(&Permission::Storage) {
        return Ok(());
    }
    // The sandbox has better words for a file that is no component.
    let Ok(DecodedWasm::Component(resolve, _)) = wit_component::decode(component) else {
        return Ok(());
    };
    let mut functions = resolve
        .interfaces
        .iter()
        .flat_map(|(_, one)| one.functions.keys());
    if functions.any(|name| name.starts_with("storage-")) {
        bail!(
            "missing permission: the plugin uses storage, but \"storage\" is not in the \
             `permissions` of plugin.toml"
        );
    }
    Ok(())
}

/// The compiler that belongs to this program: next to an installed one, or where the build left
/// it. The sandbox accepts only the exact file it was built with.
fn helper() -> Result<PathBuf> {
    let installed = std::env::current_exe()
        .and_then(fs::canonicalize)
        .context("cannot find the folder of lyracord")?
        .parent()
        .and_then(Path::parent)
        .map(|root| root.join("libexec/lyracord-wasm-compiler"))
        .filter(|path| path.is_file());
    Ok(installed.unwrap_or_else(|| built_helper().to_owned()))
}

fn report(trial: &Trial) -> Result<()> {
    for line in &trial.events {
        print!("{}", page::foreign("  ", line));
    }
    for line in &trial.log {
        print!("{}", page::foreign("  Log      ", &quoted(line, LINE)));
    }
    let Some(reason) = &trial.fault else {
        println!("OK: the plugin starts, answers and stops in the sandbox.");
        return Ok(());
    };
    let mut told = format!("the plugin {}", clean(reason));
    if reason.contains(&SandboxError::Identity.to_string()) {
        told += ". plugin.wasm was built with another plugin.toml. Run: lyracord plugin build";
    } else {
        told += ". The limits are in docs/plugins.md";
    }
    bail!(told)
}
