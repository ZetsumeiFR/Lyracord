use lyracord_api::Telemetry;

use super::*;

#[test]
fn plugins_run_in_id_order_and_each_gets_the_value_of_the_one_before() {
    let bench = Bench::new();
    for id in ["c", "a", "b"] {
        bench.start(Probe::appending(id));
    }
    assert_eq!(bench.send("x"), Some("x a b c".to_owned()));
}

#[test]
fn a_block_ends_the_chain() {
    let bench = Bench::new();
    let journal = Journal::default();
    let seen = journal.clone();
    bench.start(Probe::appending("a"));
    bench.start(Probe::new("b").on_message(|_, _| Ok(Verdict::Block)));
    bench.start(Probe::new("c").on_message(move |_, _| {
        seen.add("c was asked");
        Ok(Verdict::Pass)
    }));
    assert_eq!(bench.send("x"), None);
    assert_eq!(journal.take(), [""; 0]);
    assert_eq!(bench.state("b"), PluginState::Enabled);
}

#[test]
fn a_failing_plugin_is_faulted_and_the_value_before_it_goes_on() {
    type Answer = fn(&dyn Host, &MessageSend) -> Result<Verdict<String>, PluginError>;
    /// Dropping this panics once more, outside the plugin.
    struct Again;
    impl Drop for Again {
        fn drop(&mut self) {
            panic!("{SECRET}");
        }
    }
    let cases: [(Answer, &str); 4] = [
        (
            |_, event| panic!("{}", event.text),
            "crashed while handling a message",
        ),
        (
            |_, _| std::panic::panic_any(Again),
            "crashed while handling a message",
        ),
        (
            |_, event| Err(PluginError(event.text.clone())),
            "failed while handling a message",
        ),
        (
            |_, _| Ok(Verdict::Replace(" \n".to_owned())),
            "gave an unusable answer while handling a message",
        ),
    ];
    for (answer, reason) in cases {
        let bench = Bench::new();
        let journal = Journal::default();
        let calls = journal.clone();
        bench.start(Probe::appending("a"));
        // Its error text is the untrusted kind.
        bench.start_guest(Probe::new("b").on_message(move |host, event| {
            calls.add("asked");
            answer(host, event)
        }));
        bench.start(Probe::appending("c"));
        assert_eq!(bench.send(SECRET), Some(format!("{SECRET} a c")));
        assert_eq!(bench.state("b"), faulted(reason));
        assert_eq!(bench.send("x"), Some("x a c".to_owned()));
        assert_eq!(journal.take(), ["asked"]);
    }
}

#[test]
fn an_empty_message_may_stay_empty() {
    let bench = Bench::new();
    bench.start(Probe::new("a").on_message(|_, _| Ok(Verdict::Replace(String::new()))));
    assert_eq!(bench.send(""), Some(String::new()));
    assert_eq!(bench.state("a"), PluginState::Enabled);
}

#[test]
fn a_plugin_gets_only_events_whose_site_and_permission_it_names() {
    let bench = Bench::new();
    bench.start(Probe::appending("new-only").with(|manifest| {
        manifest.permissions = [Permission::MessageSend].into();
    }));
    bench.start(Probe::appending("no-site").with(|manifest| {
        manifest.required_sites = [SiteId::Typing].into();
    }));
    bench.start(Probe::appending("optional").with(|manifest| {
        manifest.required_sites = [].into();
        manifest.optional_sites = [SiteId::MessageSend].into();
    }));
    assert_eq!(bench.send("x"), Some("x new-only optional".to_owned()));
    let edit = MessageSend {
        kind: MessageKind::Edit,
        ..message("x")
    };
    assert_eq!(
        text_of(bench.engine.deliver(edit)),
        Some("x optional".to_owned())
    );
}

#[test]
fn a_permission_withdrawn_between_two_messages_stops_the_second() {
    let bench = Bench::new();
    let id = plugin_id("guest");
    bench.add(Probe::appending("guest"), Origin::ThirdParty);
    bench.change(|edit| {
        edit.set_wanted(&id, true);
        edit.grant(
            &id,
            &[Permission::MessageSend, Permission::MessageEdit].into(),
        );
    });
    assert_eq!(bench.send("x"), Some("x guest".to_owned()));
    bench.change(|edit| edit.revoke_permissions(&id));
    assert_eq!(bench.send("x"), Some("x".to_owned()));
    assert_eq!(
        bench.state("guest"),
        unavailable(
            "needs your permission: message-send, message-edit. Run `lyracord plugin enable guest`"
        )
    );
}

#[test]
fn an_upload_name_must_stay_a_file_name() {
    let upload = |answer: &str| {
        let bench = Bench::new();
        bench.start(Probe::new("one").with(|manifest| {
            manifest.required_sites = [SiteId::UploadName].into();
            manifest.permissions = [Permission::UploadName].into();
        }));
        let name = format!("ask:{answer}");
        let outcome = bench.engine.deliver(UploadName { name: name.clone() });
        match outcome {
            Outcome::Continue(event) if event.name == name => bench.state("one"),
            Outcome::Continue(event) => {
                assert_eq!(event.name, answer);
                bench.state("one")
            }
            Outcome::Blocked => panic!("blocked"),
        }
    };
    let long = "a".repeat(256);
    for bad in ["", " ", ".", "..", "a/b.png", "a\\b.png", "a\0.png", &long] {
        assert_eq!(
            upload(bad),
            faulted("gave an unusable answer while handling an upload"),
            "{bad:?}"
        );
    }
    for good in ["a.png", "né.tar.gz", &long[1..]] {
        assert_eq!(upload(good), PluginState::Enabled, "{good:?}");
    }
}

#[test]
fn typing_can_be_blocked_and_a_report_passes_by_default() {
    let bench = Bench::new();
    bench.start(Probe::new("one").with(|manifest| {
        manifest.required_sites = [SiteId::Typing, SiteId::Telemetry].into();
        manifest.permissions = [Permission::Typing, Permission::Telemetry].into();
    }));
    let typing = Typing {
        channel: ChannelId(1),
    };
    assert_eq!(bench.engine.deliver(typing), Outcome::Blocked);
    assert_eq!(
        bench.engine.deliver(Telemetry::Crash),
        Outcome::Continue(Telemetry::Crash)
    );
}
