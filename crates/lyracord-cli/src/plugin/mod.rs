//! `lyracord plugin`: everything about plugins without the client's settings pages, and the tools of a plugin
//! author.

mod build;
mod check;
mod consent;
mod create;
mod page;
mod project;
mod running;
mod settings;
mod trial;

use std::io::{self, Write};
use std::path::PathBuf;

use lyracord_api::{PluginId, SettingKey};

/// Turn plugins on and off, change their settings, and write new ones.
#[derive(clap::Subcommand)]
pub enum Command {
    /// Show every plugin, whether it is on, and its settings.
    List,
    /// Turn a plugin on. One of another author is shown first and needs your consent.
    Enable {
        id: PluginId,
        /// Agree without the question to the file with this SHA-256, and to no other.
        #[arg(long, value_name = "SHA256")]
        accept: Option<String>,
    },
    /// Turn a plugin off.
    Disable { id: PluginId },
    /// Change a setting of a plugin.
    Set {
        id: PluginId,
        key: SettingKey,
        #[arg(allow_hyphen_values = true)]
        value: String,
    },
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
        let text = match self {
            Self::List => settings::list()?,
            Self::Enable { id, accept } => settings::enable(&id, accept.as_deref())?,
            Self::Disable { id } => settings::disable(&id)?,
            Self::Set { id, key, value } => settings::set(&id, &key, &value)?,
            Self::New { id } => return create::run(&id),
            Self::Build { folder } => return build::run(&folder),
            Self::Check { folder } => return check::run(&folder),
        };
        io::stdout().write_all(text.as_bytes())?;
        Ok(())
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
