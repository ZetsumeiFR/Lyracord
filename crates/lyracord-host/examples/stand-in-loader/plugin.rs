//! A plugin that only the tests have.

use std::collections::BTreeSet;

use lyracord_api::{Host, Manifest, Permission, Plugin, PluginError, SettingsSchema};

pub struct Extra {
    hangs: bool,
    manifest: Manifest,
}

impl Extra {
    pub fn new(kind: &str) -> Self {
        Self {
            hangs: kind == "hang",
            manifest: Manifest {
                id: "extra".parse().expect("valid"),
                name: "Extra".to_owned(),
                description: String::new(),
                version: env!("CARGO_PKG_VERSION").parse().expect("valid"),
                authors: vec![],
                required_sites: BTreeSet::new(),
                optional_sites: BTreeSet::new(),
                permissions: BTreeSet::from([Permission::Storage]),
                settings: SettingsSchema::default(),
            },
        }
    }
}

impl Plugin for Extra {
    fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    fn enable(&mut self, host: &dyn Host) -> Result<(), PluginError> {
        if self.hangs {
            loop {
                std::thread::park();
            }
        }
        // Large, so that saving it takes a while.
        host.storage_set("kept", &vec![b'k'; 900_000])?;
        Ok(())
    }
}
