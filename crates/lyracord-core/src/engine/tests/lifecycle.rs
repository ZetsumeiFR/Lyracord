use lyracord_api::SettingValue;

use super::super::RegisterError;
use super::*;

#[test]
fn a_plugin_goes_through_every_state_of_a_normal_life() {
    let bench = Bench::new();
    let journal = Journal::default();
    let note = |name: &'static str| {
        let (engine, journal) = (bench.engine.clone(), journal.clone());
        move |_: &dyn Host| {
            journal.add(format!("{name}: {:?}", state_in(&engine, "one")));
            Ok(())
        }
    };
    let probe = Probe::new("one")
        .on_enable(note("enable"))
        .on_disable(note("disable"));

    bench.add(probe, Origin::BuiltIn);
    assert_eq!(bench.state("one"), PluginState::Disabled);
    bench.want("one", true);
    assert_eq!(bench.state("one"), PluginState::Enabled);
    bench.want("one", false);
    assert_eq!(bench.state("one"), PluginState::Disabled);
    assert_eq!(journal.take(), ["enable: Enabling", "disable: Disabling"]);
}

#[test]
fn a_plugin_waits_for_its_required_sites_and_stops_when_one_goes() {
    let bench = Bench::new();
    let journal = Journal::default();
    bench.engine.set_ready_sites([SiteId::Ui].into());
    bench.start(
        Probe::appending("one")
            .journaled(&journal)
            .with(|manifest| {
                manifest.required_sites = [SiteId::MessageSend, SiteId::Typing].into();
            }),
    );
    assert_eq!(
        bench.state("one"),
        unavailable("not ready in Discord: message-send, typing")
    );
    assert_eq!(bench.send("a"), Some("a".to_owned()));
    assert_eq!(journal.take(), [""; 0]);

    bench
        .engine
        .set_ready_sites([SiteId::MessageSend, SiteId::Typing].into());
    assert_eq!(bench.state("one"), PluginState::Enabled);
    assert_eq!(bench.send("a"), Some("a one".to_owned()));

    bench.engine.set_ready_sites([SiteId::MessageSend].into());
    assert_eq!(
        bench.state("one"),
        unavailable("not ready in Discord: typing")
    );
    assert_eq!(journal.take(), ["one on", "one off"]);
}

#[test]
fn a_missing_optional_site_does_not_stop_a_plugin() {
    let bench = Bench::new();
    bench.engine.set_ready_sites([SiteId::MessageSend].into());
    bench.start(Probe::appending("one").with(|manifest| {
        manifest.optional_sites = [SiteId::Ui].into();
    }));
    assert_eq!(bench.state("one"), PluginState::Enabled);
    assert_eq!(bench.send("a"), Some("a one".to_owned()));
}

#[test]
fn a_third_party_plugin_waits_for_every_permission_and_a_built_in_one_does_not() {
    let bench = Bench::new();
    let journal = Journal::default();
    bench.add(Probe::new("guest").journaled(&journal), Origin::ThirdParty);
    bench.add(Probe::new("own"), Origin::BuiltIn);
    bench.change(|edit| {
        edit.set_wanted(&plugin_id("guest"), true);
        edit.set_wanted(&plugin_id("own"), true);
        edit.grant(&plugin_id("guest"), &[Permission::MessageSend].into());
    });
    assert_eq!(
        bench.state("guest"),
        unavailable("needs your permission: message-edit. Run `lyracord plugin enable guest`")
    );
    assert_eq!(bench.state("own"), PluginState::Enabled);
    assert_eq!(journal.take(), [""; 0]);

    bench.change(|edit| edit.grant(&plugin_id("guest"), &[Permission::MessageEdit].into()));
    assert_eq!(bench.state("guest"), PluginState::Enabled);
    assert_eq!(journal.take(), ["guest on"]);
}

#[test]
fn a_plugin_hears_of_changes_to_its_own_settings_only() {
    let bench = Bench::new();
    let journal = Journal::default();
    let seen = journal.clone();
    let probe = Probe::new("one").on_settings(move |host| {
        let value = host.setting(&speed())?;
        seen.add(format!("{value:?}"));
        match value {
            SettingValue::Integer(9) => Err(PluginError("too fast".to_owned())),
            _ => Ok(()),
        }
    });
    let manifest = probe.manifest.clone();
    let set = |value| {
        bench.change(|edit| {
            edit.set_value(&manifest, &speed(), SettingValue::Integer(value))
                .expect("allowed");
        });
    };
    bench.add(probe, Origin::BuiltIn);
    set(4);
    bench.want("one", true);
    bench.want("other", true);
    set(4);
    assert_eq!(journal.take(), [""; 0]);
    set(5);
    assert_eq!(journal.take(), ["Integer(5)"]);
    set(9);
    assert_eq!(
        bench.state("one"),
        faulted("failed while reading its new settings: too fast")
    );
}

#[test]
fn storage_needs_its_permission_in_the_manifest() {
    let bench = Bench::new();
    let journal = Journal::default();
    for (id, declared) in [("with", true), ("without", false)] {
        let journal = journal.clone();
        let probe = Probe::new(id).on_enable(move |host| {
            let results = [
                host.storage_set("key", b"value"),
                host.storage_get("key").map(drop),
                host.storage_remove("key"),
            ];
            let denied = Err(HostError::PermissionDenied(Permission::Storage));
            journal.add(format!(
                "{id}: {} allowed, {} denied",
                results.iter().filter(|one| one.is_ok()).count(),
                results.iter().filter(|one| **one == denied).count()
            ));
            Ok(())
        });
        bench.start(if declared {
            probe.with(needs_storage)
        } else {
            probe
        });
    }
    assert_eq!(
        journal.take(),
        ["with: 3 allowed, 0 denied", "without: 0 allowed, 3 denied"]
    );
}

#[test]
fn a_plugin_with_a_taken_id_or_no_readable_manifest_is_refused() {
    struct NoManifest;
    impl Plugin for NoManifest {
        fn manifest(&self) -> &Manifest {
            panic!("{SECRET}")
        }
    }
    let bench = Bench::new();
    bench.start(Probe::appending("one"));
    assert_eq!(
        bench
            .engine
            .register(Box::new(Probe::new("one")), Origin::ThirdParty),
        Err(RegisterError::Taken(plugin_id("one")))
    );
    assert_eq!(
        bench
            .engine
            .register(Box::new(NoManifest), Origin::ThirdParty),
        Err(RegisterError::NoManifest)
    );
    assert_eq!(bench.send("a"), Some("a one".to_owned()));
}
