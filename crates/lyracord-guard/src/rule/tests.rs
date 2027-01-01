use super::*;

const CODE: &str = "0123456789abcdef0123456789abcdef01234567";
type Entry = (Option<Key>, Value);

fn text(key: Key, value: &str) -> Entry {
    (Some(key), Value::Text(value.to_owned()))
}

/// What the client starts every request with.
fn base() -> Vec<Entry> {
    vec![
        (Some(Key::Class), Value::OrdinaryPassword),
        text(Key::Service, "com.discord.libdiscord.storage.integrated"),
        text(Key::Account, "account/token"),
    ]
}

fn with(more: &[Entry]) -> Vec<Entry> {
    [base(), more.to_vec()].concat()
}

fn without(key: Key) -> Vec<Entry> {
    let mut request = base();
    request.retain(|(known, _)| *known != Some(key));
    request
}

fn named(service: &str) -> Vec<Entry> {
    let mut request = without(Key::Service);
    request.push(text(Key::Service, service));
    request
}

const CALLS: [Call; 4] = [Call::Add, Call::Find, Call::Update, Call::Delete];

#[test]
fn every_request_of_the_client_is_about_a_record_of_this_copy() {
    let expected = format!("dev.lyracord.phoenix.{CODE}.integrated");
    let secret = (Some(Key::Secret), Value::Data);
    let accessible = text(Key::Accessible, "cku");
    let flag = |key| (Some(key), Value::Flag(true));
    for (call, request) in [
        (Call::Add, with(std::slice::from_ref(&secret))),
        (
            Call::Add,
            with(&[
                secret,
                accessible,
                text(Key::Label, "l"),
                text(Key::Description, "d"),
                text(Key::Comment, "c"),
            ]),
        ),
        (Call::Find, base()),
        (Call::Find, with(&[flag(Key::ReturnData)])),
        (Call::Find, with(&[flag(Key::ReturnAttributes)])),
        (
            Call::Find,
            with(&[flag(Key::ReturnData), flag(Key::ReturnAttributes)]),
        ),
        (Call::Update, base()),
        (Call::Delete, base()),
        (
            Call::Delete,
            with(&[(Some(Key::DataProtection), Value::Flag(false))]),
        ),
    ] {
        assert_eq!(
            own_name(call, &request, CODE),
            Ok(expected.clone()),
            "{call:?} {request:?}"
        );
    }
    let canary = named("com.discord.libdiscord.storage.discordcanary");
    assert_eq!(
        own_name(Call::Find, &canary, CODE),
        Ok(format!("dev.lyracord.phoenix.{CODE}.discordcanary"))
    );
}

#[test]
fn other_records_do_not_exist_here() {
    for service in [
        "discord Safe Storage",
        "Chromium Safe Storage",
        "com.discord.libdiscord.storage",
        "com.discord.libdiscord.storage.",
        "com.discord.libdiscord.storage.other",
        "com.discord.libdiscord.storage.integrated.",
        " com.discord.libdiscord.storage.integrated",
        "COM.DISCORD.LIBDISCORD.STORAGE.INTEGRATED",
        "dev.lyracord.phoenix.0.integrated",
        "",
    ] {
        for call in CALLS {
            assert_eq!(
                own_name(call, &named(service), CODE),
                Err(Refusal::Foreign),
                "{call:?} {service:?}"
            );
        }
    }
}

#[test]
fn what_needs_a_certificate_of_apple_is_refused_as_macos_does() {
    for more in [
        (Some(Key::DataProtection), Value::Flag(true)),
        text(Key::AccessGroup, "com.hnc.Discord"),
    ] {
        for call in CALLS {
            let request = with(std::slice::from_ref(&more));
            assert_eq!(
                own_name(call, &request, CODE),
                Err(Refusal::NoEntitlement),
                "{call:?} {more:?}"
            );
        }
    }
}

#[test]
fn what_is_not_understood_is_refused() {
    let twice = with(&[text(Key::Service, "discord Safe Storage")]);
    let wrong_type = |key, value| {
        let mut request = without(key);
        request.push((Some(key), value));
        request
    };
    for request in [
        Vec::new(),
        with(&[(None, Value::Other)]),
        with(&[(None, Value::Flag(false))]),
        without(Key::Class),
        without(Key::Service),
        without(Key::Account),
        wrong_type(Key::Class, Value::Other),
        wrong_type(Key::Class, Value::Text("inet".to_owned())),
        wrong_type(Key::Service, Value::Data),
        wrong_type(Key::Service, Value::Other),
        wrong_type(Key::Account, Value::Data),
        with(&[(Some(Key::DataProtection), Value::Other)]),
        twice,
    ] {
        for call in CALLS {
            assert_eq!(
                own_name(call, &request, CODE),
                Err(Refusal::Unknown),
                "{call:?} {request:?}"
            );
        }
    }
}

#[test]
fn a_part_belongs_to_the_calls_that_the_client_makes_with_it() {
    let secret = (Some(Key::Secret), Value::Data);
    let wrong = (Some(Key::Secret), Value::Other);
    let returns = (Some(Key::ReturnData), Value::Flag(true));
    for (call, more) in [
        (Call::Find, secret.clone()),
        (Call::Delete, secret.clone()),
        (Call::Update, secret),
        (Call::Add, wrong),
        (Call::Add, returns.clone()),
        (Call::Delete, returns),
        (Call::Find, (Some(Key::ReturnData), Value::Other)),
        (Call::Find, text(Key::Label, "l")),
    ] {
        let request = with(std::slice::from_ref(&more));
        assert_eq!(
            own_name(call, &request, CODE),
            Err(Refusal::Unknown),
            "{call:?} {more:?}"
        );
    }
}

#[test]
fn a_change_never_gives_a_record_another_name() {
    let secret = (Some(Key::Secret), Value::Data);
    assert!(may_change(std::slice::from_ref(&secret)));
    assert!(may_change(&[secret.clone(), text(Key::Accessible, "cku")]));
    for changes in [
        Vec::new(),
        vec![secret.clone(), text(Key::Service, "x")],
        vec![secret.clone(), text(Key::Account, "x")],
        vec![secret.clone(), text(Key::AccessGroup, "x")],
        vec![secret, (None, Value::Other)],
        vec![(Some(Key::Secret), Value::Other)],
    ] {
        assert!(!may_change(&changes), "{changes:?}");
    }
}
