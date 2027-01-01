//! The files of a plugin.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use lyracord_api::Manifest;
use lyracord_wasm::{API_VERSION, SandboxError, parse_manifest, quoted};

use super::{page, require_free_id};

pub struct Project {
    pub folder: PathBuf,
    pub manifest: Manifest,
}

impl Project {
    pub fn open(folder: &Path) -> Result<Self> {
        let folder = fs::canonicalize(folder)
            .with_context(|| format!("cannot open the folder {}", folder.display()))?;
        let text = match fs::read_to_string(folder.join("plugin.toml")) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => bail!(
                "there is no plugin.toml in {}. Go to the folder of a plugin, or create one with \
                 `lyracord plugin new <id>`.",
                folder.display()
            ),
            Err(error) => return Err(error).context("cannot read plugin.toml"),
        };
        let manifest = parse_manifest(&text).map_err(explain)?;
        require_free_id(&manifest.id)?;
        Ok(Self { folder, manifest })
    }

    pub fn component(&self) -> PathBuf {
        self.folder.join("plugin.wasm")
    }

    pub fn has_source(&self) -> bool {
        self.folder.join("Cargo.toml").exists()
    }
}

/// What the client says in a few words, for the author of the file.
pub fn explain(error: SandboxError) -> anyhow::Error {
    match error {
        // The problem can quote the file. Its lines tell the place there, and some only underline a part,
        // which says nothing without the blanks.
        SandboxError::Manifest(problem) => {
            let problem = problem.to_string();
            let lines: String = problem
                .lines()
                .filter(|line| line.contains(|one| !" |^".contains(one)))
                .map(|line| page::foreign("  Problem  ", &quoted(line, 400)))
                .collect();
            anyhow!("plugin.toml is not right:\n{}", lines.trim_end())
        }
        SandboxError::Version => anyhow!(
            "plugin.toml asks for another version of the plugin interface. This Lyracord has \
             api-version = \"{API_VERSION}\"."
        ),
        other => other.into(),
    }
}
