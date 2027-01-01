//! A secret service that the tests script: questions to the user, large, broken and missing answers.
#![cfg(target_os = "linux")]

mod support;

use std::{
    collections::HashMap,
    ops::ControlFlow,
    sync::mpsc,
    time::{Duration, Instant},
};

use lyracord_secrets::{Keyring, Proxy, keyring};
use support::{
    Bus, COLLECTION, Client, ITEM, LOGIN, PROPERTIES, REGULAR, SECRETS, SERVICE_PATH, answer,
    attributes, path, run, serve,
};
use zbus::{Message, OwnedObjectPath, OwnedVariant, Variant};

const OWN: &str = "lyracord.libdiscord.storage.integrated";
const ITEM_PATH: &str = "/org/freedesktop/secrets/collection/login/1";
const PROMPT: &str = "/org/freedesktop/secrets/prompt/p1";

fn start(bus: &Bus) -> Proxy {
    Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap()
}

fn member(call: &Message) -> String {
    call.header().member().unwrap().to_string()
}

/// The attributes of a search.
fn wanted(call: &Message) -> HashMap<String, String> {
    call.body().deserialize().unwrap()
}

fn paths(numbers: impl Iterator<Item = usize>) -> Vec<OwnedObjectPath> {
    numbers
        .map(|number| path(&format!("{LOGIN}/{number}")))
        .collect()
}

/// A keyring that asks the user before it unlocks.
fn asks(bus: &Bus, dismissed: bool) {
    serve(bus, SECRETS, move |service, call| {
        let nothing = Variant::from("");
        match member(call).as_str() {
            "OpenSession" => {
                answer(
                    service,
                    call,
                    &(nothing, path("/org/freedesktop/secrets/session/s1")),
                );
            }
            "ReadAlias" => answer(service, call, &path(LOGIN)),
            "Get" => answer(service, call, &Variant::from(vec![path(LOGIN)])),
            "Unlock" => answer(
                service,
                call,
                &(Vec::<OwnedObjectPath>::new(), path(PROMPT)),
            ),
            "Prompt" => {
                answer(service, call, &());
                let result = Variant::from(vec![path(LOGIN)]);
                let completed =
                    Message::signal(PROMPT, "org.freedesktop.Secret.Prompt", "Completed")
                        .build(&(dismissed, result))
                        .unwrap();
                service.send(&completed);
            }
            "GetAll" => answer(service, call, &HashMap::<String, OwnedVariant>::new()),
            other => panic!("{other}"),
        }
        ControlFlow::Continue(())
    });
}

#[test]
fn a_question_to_the_user_is_answered_or_dismissed() {
    for version in ["0.6", "0.7"] {
        for dismissed in [false, true] {
            let bus = Bus::start();
            asks(&bus, dismissed);
            let proxy = start(&bus);
            let output = run(&bus, proxy.address(), &[version, "plain", "unlock"]);
            assert_eq!(output.status.success(), !dismissed, "{version} {output:?}");
        }
    }
}

#[test]
fn a_large_reply_arrives_without_the_records_of_others() {
    const MANY: usize = 15_000;
    let bus = Bus::start();
    serve(&bus, SECRETS, |service, call| {
        // The proxy asks for the name alone.
        let found = match wanted(call).len() {
            1 => paths((0..MANY).filter(|number| number % 1000 != 0)),
            _ => paths(0..MANY),
        };
        answer(service, call, &(found, Vec::<OwnedObjectPath>::new()));
        ControlFlow::Continue(())
    });
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    let found = client.search(&attributes(REGULAR, "1:token")).unwrap();
    assert_eq!(found.len(), MANY - MANY.div_ceil(1000));
    assert!(!found.contains(&format!("{LOGIN}/1000")) && found.contains(&format!("{LOGIN}/1001")));
}

#[test]
fn a_broken_reply_becomes_an_error_and_the_connection_stays() {
    let bus = Bus::start();
    serve(&bus, SECRETS, |service, call| {
        match member(call).as_str() {
            "SearchItems" if wanted(call).len() == 1 => {
                answer(
                    service,
                    call,
                    &(vec![path(ITEM_PATH)], Vec::<OwnedObjectPath>::new()),
                );
            }
            "SearchItems" => answer(service, call, &"text"),
            "Get" => {
                let (_, name): (String, String) = call.body().deserialize().unwrap();
                let collections = Variant::from(vec![path(LOGIN)]);
                let text = Variant::from("text");
                answer(
                    service,
                    call,
                    if name == "Collections" {
                        &collections
                    } else {
                        &text
                    },
                );
            }
            "GetAll" => {
                answer(
                    service,
                    call,
                    &HashMap::from([("Attributes", Variant::from(1u32))]),
                );
            }
            _ => answer(service, call, &path("/")),
        }
        ControlFlow::Continue(())
    });
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    let invalid = "org.freedesktop.DBus.Error.InvalidArgs";
    assert_eq!(
        client
            .search(&attributes(REGULAR, "1:token"))
            .unwrap_err()
            .0,
        invalid
    );
    assert_eq!(
        client.get(ITEM_PATH, ITEM, "Attributes").unwrap_err().0,
        invalid
    );
    assert_eq!(
        client.get(LOGIN, COLLECTION, "Items").unwrap_err().0,
        invalid
    );
    let all = client.call(SECRETS, ITEM_PATH, PROPERTIES, "GetAll", &ITEM);
    assert_eq!(all.unwrap_err().0, invalid);
    let alias: OwnedObjectPath = client
        .service("ReadAlias", &"default")
        .unwrap()
        .body()
        .deserialize()
        .unwrap();
    assert_eq!(alias, path("/"));
}

#[test]
fn a_change_signal_carries_the_name_that_the_client_knows() {
    let bus = Bus::start();
    let changed = |item: &str, service: &str| {
        let changed =
            HashMap::from([("Attributes", Variant::from(attributes(service, "1:token")))]);
        Message::signal(item, PROPERTIES, "PropertiesChanged")
            .build(&(ITEM, changed, Vec::<&str>::new()))
            .unwrap()
    };
    // An own record, one that just got the regular name, and a record of a regular client.
    let other = "/org/freedesktop/secrets/collection/login/2";
    let signals = [
        changed(ITEM_PATH, REGULAR),
        changed(other, REGULAR),
        changed(ITEM_PATH, OWN),
    ];
    serve(&bus, SECRETS, move |service, call| {
        if member(call) == "Ping" {
            signals.iter().for_each(|signal| service.send(signal));
            answer(service, call, &());
        } else {
            answer(
                service,
                call,
                &(vec![path(ITEM_PATH)], Vec::<OwnedObjectPath>::new()),
            );
        }
        ControlFlow::Continue(())
    });
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    client.watch("type='signal',member='PropertiesChanged'");
    client
        .call(
            SECRETS,
            SERVICE_PATH,
            "org.freedesktop.DBus.Peer",
            "Ping",
            &(),
        )
        .unwrap();
    let mut signals = client.signals_so_far();
    signals.retain(|signal| signal.header().member().unwrap().as_str() == "PropertiesChanged");
    assert_eq!(
        signals.len(),
        1,
        "the name of the regular client was passed on"
    );
    let body = signals[0].body();
    let (_, changed, _): (String, HashMap<String, OwnedVariant>, Vec<String>) =
        body.deserialize().unwrap();
    let seen = HashMap::<String, String>::try_from(changed["Attributes"].clone()).unwrap();
    assert_eq!(seen["service"], REGULAR);
}

/// The service does not list a deleted record any more when its last signals arrive.
#[test]
fn signals_about_a_record_that_is_gone_still_reach_the_client() {
    let bus = Bus::start();
    let signal = |member: &str, item: &str| {
        Message::signal(LOGIN, COLLECTION, member)
            .build(&path(item))
            .unwrap()
    };
    let other = "/org/freedesktop/secrets/collection/login/2";
    let signals = [
        signal("ItemChanged", other),
        signal("ItemDeleted", other),
        signal("ItemChanged", ITEM_PATH),
        signal("ItemDeleted", ITEM_PATH),
    ];
    let mut listed = vec![path(ITEM_PATH)];
    serve(&bus, SECRETS, move |service, call| {
        if member(call) == "Ping" {
            listed.clear();
            signals.iter().for_each(|signal| service.send(signal));
            answer(service, call, &());
        } else {
            answer(service, call, &(&listed, Vec::<OwnedObjectPath>::new()));
        }
        ControlFlow::Continue(())
    });
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    client.watch("type='signal',interface='org.freedesktop.Secret.Collection'");
    assert_eq!(
        client.search(&attributes(REGULAR, "1:token")).unwrap(),
        [ITEM_PATH]
    );
    client
        .call(
            SECRETS,
            SERVICE_PATH,
            "org.freedesktop.DBus.Peer",
            "Ping",
            &(),
        )
        .unwrap();
    let seen: Vec<(String, String)> = client
        .signals_so_far()
        .iter()
        .filter(|signal| signal.header().member().unwrap().starts_with("Item"))
        .map(|signal| {
            let item: OwnedObjectPath = signal.body().deserialize().unwrap();
            (
                signal.header().member().unwrap().to_string(),
                item.to_string(),
            )
        })
        .collect();
    let expected = ["ItemChanged", "ItemDeleted"];
    assert_eq!(
        seen,
        expected.map(|member| (member.to_owned(), ITEM_PATH.to_owned()))
    );
}

#[test]
fn a_stuck_keyring_holds_up_nothing_else() {
    let bus = Bus::start();
    let (asked, was_asked) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let service = serve(&bus, SECRETS, move |_, _| {
        asked.send(()).unwrap();
        // It never answers, and ends when the test does.
        let _ = released.recv();
        ControlFlow::Break(())
    });
    let proxy = start(&bus);
    let mut stuck = Client::connect(proxy.address());
    let delete = support::message(SECRETS, ITEM_PATH, ITEM, "Delete", &());
    stuck.send(&delete);
    was_asked.recv_timeout(support::PATIENCE).unwrap();
    // The same connection, and another one.
    stuck.bus("GetId", &()).unwrap();
    Client::connect(proxy.address()).bus("GetId", &()).unwrap();
    // The end does not wait for the keyring either.
    let before = Instant::now();
    drop(proxy);
    assert!(stuck.ended());
    assert!(before.elapsed() < Duration::from_secs(20));
    drop(release);
    service.join().unwrap();
}

#[test]
fn a_missing_keyring_looks_as_it_does_without_the_proxy() {
    let bus = Bus::start();
    let proxy = start(&bus);
    for address in [bus.address(), proxy.address().to_owned()] {
        let mut client = Client::connect(&address);
        let unknown = "org.freedesktop.DBus.Error.ServiceUnknown";
        assert_eq!(
            client
                .search(&attributes(REGULAR, "1:token"))
                .unwrap_err()
                .0,
            unknown
        );
        assert_eq!(
            client.item(ITEM_PATH, "Delete", &()).unwrap_err().0,
            unknown
        );
    }
}

#[test]
fn the_keyring_never_hears_the_regular_name_from_the_client() {
    let bus = Bus::start();
    let (heard, names) = mpsc::channel();
    serve(&bus, SECRETS, move |service, call| {
        heard
            .send((call.header().sender().unwrap().to_string(), wanted(call)))
            .unwrap();
        let none = Vec::<OwnedObjectPath>::new();
        answer(service, call, &(&none, &none));
        ControlFlow::Continue(())
    });
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    client.search(&attributes(REGULAR, "1:token")).unwrap();
    let (sender, attributes) = names.recv().unwrap();
    assert_eq!(sender, client.name);
    assert_eq!(
        attributes,
        HashMap::from(
            [
                ("service", OWN),
                ("target", "default"),
                ("username", "1:token")
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned())),
        )
    );
}

/// The rules are only proven with gnome-keyring. Another service could come up while the client runs.
#[test]
fn a_keyring_that_is_not_proven_is_not_reached() {
    let bus = Bus::start();
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    assert_eq!(keyring(&bus.address()).unwrap(), Keyring::Missing);
    let (report, reports) = mpsc::channel();
    support::serve_other_keyring(&bus, move |service, call| {
        report.send(()).unwrap();
        answer(service, call, &());
        ControlFlow::Continue(())
    });
    assert_eq!(keyring(&bus.address()).unwrap(), Keyring::Other);
    let denied = "org.freedesktop.DBus.Error.AccessDenied";
    let search = client.search(&attributes(REGULAR, "1:token"));
    assert_eq!(search.unwrap_err().0, denied);
    assert_eq!(client.item(ITEM_PATH, "Delete", &()).unwrap_err().0, denied);
    assert!(reports.try_recv().is_err(), "the other keyring was asked");
}

#[test]
fn gnome_keyring_is_known_by_its_names() {
    let bus = Bus::with_keyring();
    assert_eq!(keyring(&bus.address()).unwrap(), Keyring::Gnome);
    assert!(keyring("unix:path=/nonexistent/bus").is_err());
}
