use std::collections::BTreeSet;

use semver::Version;

use crate::{Permission, PluginId, SettingsSchema, SiteId};

/// What a plugin says about itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub id: PluginId,
    pub name: String,
    pub description: String,
    pub version: Version,
    pub authors: Vec<String>,
    /// Without every one of these the plugin cannot run.
    pub required_sites: BTreeSet<SiteId>,
    /// The plugin runs without these, with less to offer.
    pub optional_sites: BTreeSet<SiteId>,
    pub permissions: BTreeSet<Permission>,
    pub settings: SettingsSchema,
}
