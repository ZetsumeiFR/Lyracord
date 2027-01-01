use super::{Launch, Program, exchange};
use crate::SandboxError;
use std::time::Duration;
use wasmtime::{Engine, Precompiled, component::Component};

impl Program {
    fn command(&self) -> Result<Launch, SandboxError> {
        let mut launch = self.launch()?;
        launch.cmd.arg(std::process::id().to_string());
        Ok(launch)
    }
    pub(crate) fn ready(&self) -> Result<(), SandboxError> {
        if exchange(self.command()?, &[], Duration::from_secs(15), |_| {})? == b"READY" {
            Ok(())
        } else {
            Err(SandboxError::HelperProtocol)
        }
    }
    pub(crate) fn prepare(
        &self,
        bytes: &[u8],
        started: impl FnOnce(u32),
    ) -> Result<TrustedArtifact, SandboxError> {
        let artifact = exchange(self.command()?, bytes, Duration::from_secs(15), started)?;
        if Engine::detect_precompiled(&artifact) != Some(Precompiled::Component) {
            return Err(SandboxError::HelperProtocol);
        }
        Ok(TrustedArtifact(artifact))
    }
}

/// Private constructor: a version line and an ELF header are not authentication.
pub(crate) struct TrustedArtifact(Vec<u8>);
impl TrustedArtifact {
    #[allow(unsafe_code)]
    pub(crate) fn load(self, engine: &Engine) -> Result<Component, SandboxError> {
        // SAFETY: Program's only constructor authenticates the complete executable
        // against the SHA-256 embedded at this client's build, and pins its exact
        // bytes outside guest control (on macOS: the code hash of the process). Only that executable, in this invocation,
        // writes this anonymous pipe. It calls Engine::precompile_component with
        // the shared Pulley config and never executes guest code. The complete,
        // bounded frame and build id have been checked after successful child exit.
        // No API accepts serialized artifacts from a caller, disk, or cache.
        unsafe { Component::deserialize(engine, &self.0) }.map_err(|_| SandboxError::HelperProtocol)
    }
}
