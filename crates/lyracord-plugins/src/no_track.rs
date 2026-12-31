use std::convert::Infallible;

use lyracord_api::{Host, Manifest, Permission, Plugin, PluginError, SiteId, Telemetry, Verdict};

/// Stops usage and crash reports.
pub struct NoTrack(Manifest);

impl NoTrack {
    #[must_use]
    pub fn new() -> Self {
        Self(crate::manifest(
            crate::id::BuiltIn::NoTrack,
            "NoTrack",
            "Blocks Discord's usage and crash reports. It does not block other traffic, and \
             Discord's servers still see what you do there, your messages and your IP address.",
            SiteId::Telemetry,
            &[Permission::Telemetry],
            vec![],
        ))
    }
}

impl Default for NoTrack {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for NoTrack {
    fn manifest(&self) -> &Manifest {
        &self.0
    }

    fn telemetry(
        &mut self,
        _host: &dyn Host,
        _event: &Telemetry,
    ) -> Result<Verdict<Infallible>, PluginError> {
        Ok(Verdict::Block)
    }
}
