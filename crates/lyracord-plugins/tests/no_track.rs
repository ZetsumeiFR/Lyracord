mod common;

use common::report_blocked;
use lyracord_api::{Permission, Plugin, SiteId, Telemetry};
use lyracord_plugins::NoTrack;

#[test]
fn blocks_usage_and_crash_reports() {
    let mut plugin = NoTrack::new();
    assert!(report_blocked(&mut plugin, Telemetry::Usage));
    assert!(report_blocked(&mut plugin, Telemetry::Crash));
}

#[test]
fn declares_what_it_uses() {
    let plugin = NoTrack::new();
    let manifest = plugin.manifest();
    assert_eq!(manifest.id.as_str(), "no-track");
    assert!(manifest.required_sites.iter().eq([&SiteId::Telemetry]));
    assert!(manifest.permissions.iter().eq([&Permission::Telemetry]));
}
