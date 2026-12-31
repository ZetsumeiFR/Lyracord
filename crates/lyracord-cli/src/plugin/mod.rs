//! `lyracord plugin`: the tools of a plugin author.

mod build;
mod check;
mod create;
mod project;
mod trial;

use std::path::PathBuf;

use lyracord_api::PluginId;

/// Write plugins: create, build and check them.
#[derive(clap::Subcommand)]
pub enum Command {
    /// Create a plugin project in a new folder.
    New {
        /// Lowercase letters and digits in words joined by hyphens, such as `quiet-hours`.
        id: String,
    },
    /// Compile a plugin project to plugin.wasm.
    Build {
        /// The folder with plugin.toml.
        #[arg(default_value = ".")]
        folder: PathBuf,
    },
    /// Run a plugin in the sandbox with made-up events and say what is wrong with it.
    Check {
        /// The folder with plugin.toml.
        #[arg(default_value = ".")]
        folder: PathBuf,
    },
}

impl Command {
    pub fn run(self) -> anyhow::Result<()> {
        match self {
            Self::New { id } => create::run(&id),
            Self::Build { folder } => build::run(&folder),
            Self::Check { folder } => check::run(&folder),
        }
    }
}

/// The client registers its own plugins first and refuses a second one with the same id.
fn require_free_id(id: &PluginId) -> anyhow::Result<()> {
    anyhow::ensure!(
        !lyracord_plugins::is_built_in(id),
        "the id {id} belongs to a plugin that is part of Lyracord. Choose another id."
    );
    Ok(())
}

/// Text from a plugin or its files, without what could steer the terminal.
fn printable(text: &str) -> String {
    text.chars()
        .map(|one| if one.is_control() { ' ' } else { one })
        .collect()
}
