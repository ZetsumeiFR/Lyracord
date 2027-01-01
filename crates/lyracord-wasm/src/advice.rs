//! What a user can do about a plugin that does not run.
use crate::SandboxError;

/// What the engine says about a plugin that failed, with a next step. A reason of the sandbox has one
/// already, in a sentence of its own. Everything else is about what the plugin did.
pub fn failure_with_next_step(reason: &str) -> String {
    if reason.contains(". ") {
        return reason.to_owned();
    }
    format!(
        "{reason}. Turn it off and, after a few seconds, on again; if it fails again, tell its author"
    )
}

impl SandboxError {
    /// What to do next, in one sentence without the full stop.
    pub fn next_step(&self) -> &'static str {
        match self {
            Self::Component
            | Self::Manifest(_)
            | Self::FileLimit(_)
            | Self::Interface
            | Self::Guest
            | Self::Structure(_)
            | Self::PreparationLimit => {
                "Get another version of the plugin, or tell its author to run `lyracord plugin check`"
            }
            Self::Version => "Update Lyracord, or get a version of the plugin for this one",
            Self::Identity => {
                "Put plugin.toml and plugin.wasm of one version into a folder named like the plugin's id"
            }
            Self::File => {
                "Put plugin.toml and plugin.wasm, no links, into a folder named like the plugin's id"
            }
            Self::HelperUnavailable | Self::HelperProtocol | Self::Interpreter => {
                "Install Lyracord again"
            }
            Self::CompilerUnavailable | Self::PreparationInterrupted | Self::CompileTimeout => {
                "Restart Discord"
            }
            Self::FailedBefore(_) => {
                "Get another version, or try again with `lyracord plugin enable`"
            }
        }
    }

    /// What is wrong and what to do next. Holds no text from a plugin.
    pub fn with_next_step(&self) -> String {
        format!("{self}. {}", self.next_step())
    }
}
