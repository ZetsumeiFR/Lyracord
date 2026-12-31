//! What a plugin says reaches the host only while it cannot repeat private data.

use lyracord_api::SettingValue;

use super::*;

/// A bench and the log lines its host was given.
fn listening() -> (Bench, Journal) {
    let memory = Memory::default();
    let lines = memory.lines.clone();
    *memory.value.lock().expect("value") = Some(SECRET.into());
    (Bench::with(memory), lines)
}

/// Says the text in the log and in the error.
fn repeats(host: &dyn Host, text: &str) -> PluginError {
    host.log(LogLevel::Warn, text);
    PluginError(text.to_owned())
}

fn text_setting(manifest: &mut Manifest) {
    use lyracord_api::{SettingKind, SettingsSchema};
    let mut spec = manifest.settings.specs()[0].clone();
    spec.kind = SettingKind::Text {
        default: String::new(),
    };
    manifest.settings = SettingsSchema::new(vec![spec]).expect("a valid schema");
}

const WITHHELD: &str = "one Warn: (text withheld, this plugin has seen private data)";

#[test]
fn storage_mutation_answers_are_private_before_the_next_log() {
    for remove in [false, true] {
        let (bench, lines) = listening();
        bench.start_guest(Probe::new("one").with(needs_storage).on_enable(move |h| {
            if remove {
                h.storage_remove("fixture")?;
            } else {
                h.storage_set("fixture", b"value")?;
            }
            h.log(LogLevel::Warn, "operation finished");
            Ok(())
        }));
        assert_eq!(lines.take(), [WITHHELD]);
    }
}

#[test]
fn a_third_party_plugin_can_speak_before_it_sees_private_data() {
    let (bench, lines) = listening();
    bench.start_guest(Probe::new("one").on_enable(|host| Err(repeats(host, "no luck"))));
    assert_eq!(lines.take(), ["one Warn: no luck"]);
    assert_eq!(
        bench.state("one"),
        faulted("failed while starting: no luck")
    );
}

#[test]
fn a_third_party_plugin_cannot_pass_on_a_message() {
    let (bench, lines) = listening();
    bench.start_guest(
        Probe::new("one")
            .on_message(|host, event| Err(repeats(host, &event.text)))
            .on_enable(|host| {
                host.log(LogLevel::Warn, "ready");
                Ok(())
            }),
    );
    bench.send(SECRET);
    assert_eq!(lines.take(), ["one Warn: ready", WITHHELD]);
    assert_eq!(
        bench.state("one"),
        faulted("failed while handling a message")
    );

    // The same plugin object may still remember it.
    bench.want("one", false);
    bench.want("one", true);
    assert_eq!(lines.take(), [WITHHELD]);
}

#[test]
fn a_third_party_plugin_cannot_pass_on_an_upload_name() {
    let (bench, lines) = listening();
    bench.start_guest(Probe::new("one").with(|manifest| {
        manifest.required_sites = [SiteId::UploadName].into();
        manifest.permissions = [Permission::UploadName].into();
    }));
    let name = "lyracord-test.png".to_owned();
    drop(bench.engine.deliver(UploadName { name }));
    assert_eq!(
        lines.take(),
        ["one Info: (text withheld, this plugin has seen private data)"]
    );
}

#[test]
fn a_third_party_plugin_cannot_pass_on_a_setting_or_a_stored_value() {
    type Read = fn(&dyn Host) -> Result<String, HostError>;
    let reads: [Read; 2] = [
        |host| match host.setting(&speed())? {
            SettingValue::Text(text) => Ok(text),
            other => panic!("not a text: {other:?}"),
        },
        |host| {
            let stored = host.storage_get("last")?.expect("a value");
            Ok(String::from_utf8(stored).expect("text"))
        },
    ];
    for read in reads {
        let (bench, lines) = listening();
        let guest = Probe::new("one")
            .with(needs_storage)
            .with(text_setting)
            .on_enable(move |host| {
                let text = read(host)?;
                assert_eq!(text, SECRET);
                Err(repeats(host, &text))
            });
        bench.change(|edit| {
            edit.set_value(
                &guest.manifest,
                &speed(),
                SettingValue::Text(SECRET.to_owned()),
            )
            .expect("allowed");
        });
        bench.start_guest(guest);
        assert_eq!(lines.take(), [WITHHELD]);
        assert_eq!(bench.state("one"), faulted("failed while starting"));
    }
}

#[test]
fn a_built_in_plugin_is_trusted_to_keep_private_data_out() {
    let (bench, lines) = listening();
    bench.start(Probe::new("one").on_message(|host, _| Err(repeats(host, "no rule matched"))));
    bench.send(SECRET);
    assert_eq!(lines.take(), ["one Warn: no rule matched"]);
    assert_eq!(
        bench.state("one"),
        faulted("failed while handling a message: no rule matched")
    );
}

#[test]
fn an_engine_made_to_reveal_private_text_passes_everything_on() {
    let memory = Memory::default();
    let lines = memory.lines.clone();
    let bench = Bench::on(Engine::revealing_private_text(memory), HANG);
    bench.start_guest(Probe::new("one").on_message(|host, event| Err(repeats(host, &event.text))));
    bench.send("made up");
    assert_eq!(lines.take(), ["one Warn: made up"]);
    assert_eq!(
        bench.state("one"),
        faulted("failed while handling a message: made up")
    );
}
