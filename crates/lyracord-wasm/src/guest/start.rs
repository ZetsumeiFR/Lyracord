use super::{Approved, ComponentPlugin, Live};
use crate::SandboxError;
use lyracord_api::{Host, PluginError};
use lyracord_core::engine::ComponentStart;
use std::{
    sync::{Arc, atomic::Ordering},
    time::Instant,
};

impl Approved {
    fn instantiate(&mut self, attempt: &ComponentStart) -> Result<Option<Live>, SandboxError> {
        let candidate = &self.candidate;
        if self.pre.is_none() {
            let sandbox = candidate.sandbox.clone();
            let bytes = Arc::clone(&candidate.bytes);
            let worker_attempt = attempt.clone();
            let compiled = candidate.sandbox.compile_on_worker(move || {
                checkpoint!(&sandbox, Slot);
                if !worker_attempt.admit() {
                    return Ok(None);
                }
                checkpoint!(&sandbox, Compile);
                sandbox.prepare(&bytes).map(Some)
            });
            if matches!(compiled, Ok(None)) {
                return Ok(None);
            }
            checkpoint!(&candidate.sandbox, Compiled);
            if !attempt.admit() {
                return Ok(None);
            }
            if let Some(artifact) = compiled? {
                checkpoint!(&candidate.sandbox, Load);
                self.pre = Some(ComponentPlugin::link(
                    &candidate.sandbox,
                    artifact.load(&candidate.sandbox.0.engine)?,
                )?);
            }
        }
        let pre = self.pre.as_ref().ok_or(SandboxError::Interface)?;
        let Some(mut live) =
            Live::new(&candidate.sandbox, pre, attempt).map_err(|_| SandboxError::Guest)?
        else {
            return Ok(None);
        };
        checkpoint!(&candidate.sandbox, Manifest, live.store);
        if !attempt.admit() {
            return Ok(None);
        }
        let declared = live
            .api
            .call_manifest(&mut live.store)
            .map_err(|_| SandboxError::Guest)?;
        checkpoint!(&candidate.sandbox, ManifestReturned, live.store);
        if Instant::now() >= live.store.data().deadline {
            return Err(SandboxError::Guest);
        }
        if declared != candidate.text {
            return Err(SandboxError::Identity);
        }
        Ok(Some(live))
    }

    pub(super) fn activate(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        self.discard();
        let Some(attempt) = self
            .engine
            .component_start(&self.candidate.manifest.id, self.candidate.hash)
        else {
            return Ok(());
        };
        self.candidate
            .sandbox
            .0
            .enabled
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < 32).then_some(n + 1)
            })
            .map_err(|_| PluginError("32 components already enabled".into()))?;
        match self.instantiate(&attempt) {
            Ok(Some(live)) => self.live = Some(live),
            other => {
                self.candidate
                    .sandbox
                    .0
                    .enabled
                    .fetch_sub(1, Ordering::AcqRel);
                return other
                    .map(drop)
                    .map_err(|error| PluginError(error.to_string()));
            }
        }
        #[cfg(test)]
        let sandbox = self.candidate.sandbox.clone();
        let ran = self.call_armed(host, |l| {
            checkpoint!(&sandbox, Enable, l.store);
            if Instant::now() >= l.store.data().deadline {
                return Err(wasmtime::Error::msg("activation deadline"));
            }
            if !attempt.admit() {
                return Ok(false);
            }
            l.api.call_enable(&mut l.store)?;
            checkpoint!(&sandbox, Enabled, l.store);
            Ok(true)
        })?;
        if !ran {
            self.discard();
        }
        Ok(())
    }
}
