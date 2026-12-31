//! `lyracord plugin build`: cargo makes a module, which becomes a component here.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde_json::Value;
use wit_component::DecodedWasm;

use super::project::Project;

const TARGET: &str = "wasm32-unknown-unknown";

pub fn run(folder: &Path) -> Result<()> {
    let project = Project::open(folder)?;
    let component = compile(&project)?;
    // A rename, so that a failed write cannot leave half a file.
    let mut file = tempfile::NamedTempFile::new_in(&project.folder)
        .context("cannot write into the plugin's folder")?;
    file.write_all(&component)
        .context("cannot write plugin.wasm")?;
    file.persist(project.component())
        .context("cannot replace plugin.wasm")?;
    println!(
        "Built plugin.wasm of {} {}, {} KiB. Next: lyracord plugin check",
        project.manifest.id,
        project.manifest.version,
        component.len().div_ceil(1024)
    );
    Ok(())
}

/// The component as the source and `plugin.toml` are now. Writes only to cargo's own folder.
pub fn compile(project: &Project) -> Result<Vec<u8>> {
    if !project.has_source() {
        bail!(
            "there is no Cargo.toml in {}, so there is nothing to build",
            project.folder.display()
        );
    }
    require_target(&project.folder)?;
    let output = tool("cargo", &project.folder)
        .args(["build", "--release", "--lib", "--target", TARGET])
        .arg("--message-format=json-render-diagnostics")
        .stderr(Stdio::inherit())
        .output()
        .context(NO_RUST)?;
    if !output.status.success() {
        bail!("the plugin does not compile. Fix the errors above and try again.");
    }
    let module = module(project, &String::from_utf8_lossy(&output.stdout))?;
    let module =
        std::fs::read(&module).with_context(|| format!("cannot read {}", module.display()))?;
    encode(&module)
}

const NO_RUST: &str = "cannot start cargo. Install Rust from https://rustup.rs and try again";

/// In the plugin's folder, where a `rust-toolchain.toml` counts.
fn tool(name: &str, folder: &Path) -> Command {
    let mut command = Command::new(name);
    command.current_dir(folder);
    command
}

fn require_target(folder: &Path) -> Result<()> {
    let output = tool("rustc", folder)
        .args(["--print", "target-libdir", "--target", TARGET])
        .output()
        .context(NO_RUST)?;
    let library = String::from_utf8_lossy(&output.stdout);
    if output.status.success() && Path::new(library.trim()).is_dir() {
        Ok(())
    } else {
        bail!("Rust cannot compile to WebAssembly yet. Run: rustup target add {TARGET}")
    }
}

/// Finds the plugin's own module in what cargo reports.
fn module(project: &Project, messages: &str) -> Result<PathBuf> {
    let manifest = project.folder.join("Cargo.toml");
    messages
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| message["reason"] == "compiler-artifact")
        .filter(|message| message["manifest_path"].as_str().map(Path::new) == Some(&manifest))
        .filter_map(|message| {
            let files = message["filenames"].as_array()?;
            let paths = files.iter().filter_map(Value::as_str).map(PathBuf::from);
            paths
                .into_iter()
                .find(|path| path.extension().is_some_and(|end| end == "wasm"))
        })
        .next()
        .context(
            "cargo made no WebAssembly file. Cargo.toml needs: [lib] crate-type = [\"cdylib\"]",
        )
}

fn encode(module: &[u8]) -> Result<Vec<u8>> {
    let component = wit_component::ComponentEncoder::default()
        .validate(true)
        .module(module)
        .and_then(|encoder| encoder.encode())
        .context("cannot make a component of the compiled plugin")?;
    // A crate without the attribute compiles too, to a component that offers nothing.
    match wit_component::decode(&component) {
        Ok(DecodedWasm::Component(resolve, world)) if !resolve.worlds[world].exports.is_empty() => {
            Ok(component)
        }
        _ => bail!(
            "the crate exports no plugin. Put `#[lyracord_sdk::export]` above \
             `impl Plugin for ...`."
        ),
    }
}
