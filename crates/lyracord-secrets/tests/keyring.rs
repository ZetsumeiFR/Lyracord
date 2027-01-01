//! The records in a real keyring that other programs change, lock and watch meanwhile.
#![cfg(target_os = "linux")]

mod support;

use std::collections::HashMap;

use lyracord_secrets::Proxy;
use support::{
    Bus, COLLECTION, Client, ITEM, LOGIN, PROPERTIES, REGULAR, SECRETS, SERVICE, SERVICE_PATH,
    attributes, client::Refused, path, set_locked, write_regular,
};
use zbus::{Message, OwnedObjectPath, OwnedVariant, Variant, wire::Endian};

const NO_OBJECT: &str = "org.freedesktop.Secret.Error.NoSuchObject";
const LOCKED: &str = "org.freedesktop.Secret.Error.IsLocked";

fn proxied(bus: &Bus) -> (Proxy, Client) {
    let proxy = Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap();
    let client = Client::connect(proxy.address());
    (proxy, client)
}

fn name<T: std::fmt::Debug>(result: Result<T, Refused>) -> String {
    result.unwrap_err().0
}

#[test]
fn another_byte_order_works() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let (_proxy, mut client) = proxied(&bus);
    let properties = HashMap::from([
        (
            "org.freedesktop.Secret.Item.Label",
            Variant::from("Discord"),
        ),
        (
            "org.freedesktop.Secret.Item.Attributes",
            attributes(REGULAR, "1:token").into(),
        ),
    ]);
    let secret = (client.session(), &b""[..], &b"big"[..], "text/plain");
    let create = Message::method_call(LOGIN, "CreateItem")
        .destination(SECRETS)
        .interface(COLLECTION)
        .endian(Endian::Big)
        .build(&(properties, secret, true))
        .unwrap();
    client.send(&create);
    let reply = client.reply(&create).unwrap();
    let (own, _): (OwnedObjectPath, OwnedObjectPath) = reply.body().deserialize().unwrap();
    assert_eq!(client.secret(&own).unwrap(), b"big");
    let search = Message::method_call(SERVICE_PATH, "SearchItems")
        .destination(SECRETS)
        .interface(SERVICE)
        .endian(Endian::Big)
        .build(&attributes(REGULAR, "1:token"))
        .unwrap();
    client.send(&search);
    let found: (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
        client.reply(&search).unwrap().body().deserialize().unwrap();
    assert_eq!(found, (vec![own], vec![]));
    assert_eq!(bus.client().records(REGULAR), regular);
}

#[test]
fn a_record_that_another_program_changes_follows_its_new_name() {
    let bus = Bus::with_keyring();
    let (_proxy, mut client) = proxied(&bus);
    let mut other = bus.client();
    let own = client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap();

    let regular = Variant::from(attributes(REGULAR, "1:token"));
    other
        .call(
            SECRETS,
            &own,
            PROPERTIES,
            "Set",
            &(ITEM, "Attributes", regular),
        )
        .unwrap();
    assert_eq!(name(client.secret(&own)), NO_OBJECT);
    assert!(
        client
            .search(&attributes(REGULAR, "1:token"))
            .unwrap()
            .is_empty()
    );
    assert_eq!(other.secret(&own).unwrap(), b"own");

    other.item(&own, "Delete", &()).unwrap();
    client.secret(&own).unwrap_err();
    // The keyring may give the path to the next record, here one of a regular client.
    let next = other
        .create(&attributes(REGULAR, "2:token"), b"regular", true)
        .unwrap();
    assert_eq!(name(client.item(&next, "Delete", &())), NO_OBJECT);
    client.secret(&own).unwrap_err();
    assert_eq!(other.secret(&next).unwrap(), b"regular");
}

#[test]
fn signals_tell_about_own_records_only() {
    let bus = Bus::with_keyring();
    let (_proxy, mut client) = proxied(&bus);
    client.watch("type='signal',sender='org.freedesktop.secrets'");
    let mut other = bus.client();
    let label = (ITEM, "Label", Variant::from("changed"));
    let hidden = [
        attributes(REGULAR, "1:token"),
        HashMap::from([("application", "a")]),
    ]
    .map(|attributes| other.create(&attributes, b"other", true).unwrap());
    for item in &hidden {
        other
            .call(SECRETS, item, PROPERTIES, "Set", &label)
            .unwrap();
    }
    other.item(&hidden[0], "Delete", &()).unwrap();

    let own = client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap();
    client
        .call(SECRETS, &own, PROPERTIES, "Set", &label)
        .unwrap();
    other.item(&own, "Delete", &()).unwrap();
    for expected in ["ItemCreated", "ItemChanged", "ItemDeleted"] {
        // The first one of its kind is about the own record.
        let item: OwnedObjectPath = client.signal(expected).body().deserialize().unwrap();
        assert_eq!(item.as_str(), own, "{expected}");
    }
    for signal in client.signals_so_far() {
        let body = signal.body();
        let changed = body.deserialize::<(String, HashMap<String, OwnedVariant>, Vec<String>)>();
        if let Ok((_, changed, _)) = changed
            && let Some(items) = changed.get("Items")
        {
            let items = Vec::<OwnedObjectPath>::try_from(items.clone()).unwrap();
            assert!(
                hidden.iter().all(|item| !items.contains(&path(item))),
                "{items:?}"
            );
        }
    }
}

#[test]
fn a_locked_keyring_stays_usable_and_protected() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let (_proxy, mut client) = proxied(&bus);
    let own = client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap();
    set_locked(&bus, true);

    assert_eq!(
        client.search(&attributes(REGULAR, "1:token")).unwrap(),
        [own.as_str()]
    );
    assert_eq!(
        client
            .search(&HashMap::from([("target", "default")]))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(name(client.secret(&own)), LOCKED);
    for known in regular.keys() {
        assert_eq!(name(client.item(known, "Delete", &())), NO_OBJECT);
        assert_eq!(
            name(client.service("Unlock", &vec![path(known)])),
            NO_OBJECT
        );
    }

    // The user closes the question.
    client.watch("type='signal',interface='org.freedesktop.Secret.Prompt'");
    let prompt = "org.freedesktop.Secret.Prompt";
    for target in [LOGIN, &own] {
        let reply = client.service("Unlock", &vec![path(target)]).unwrap();
        let (unlocked, question): (Vec<OwnedObjectPath>, OwnedObjectPath) =
            reply.body().deserialize().unwrap();
        assert!(unlocked.is_empty());
        client
            .call(SECRETS, &question, prompt, "Dismiss", &())
            .unwrap();
        let completed = client.signal("Completed");
        let (dismissed, _): (bool, OwnedVariant) = completed.body().deserialize().unwrap();
        assert!(dismissed);
    }
    assert_eq!(name(client.secret(&own)), LOCKED);

    set_locked(&bus, false);
    assert_eq!(client.secret(&own).unwrap(), b"own");
    assert_eq!(bus.client().records(REGULAR), regular);
}

#[test]
fn a_large_secret_passes() {
    let bus = Bus::with_keyring();
    let (_proxy, mut client) = proxied(&bus);
    let secret: Vec<u8> = (0..3_000_000u32).map(|number| number as u8).collect();
    let own = client
        .create(&attributes(REGULAR, "1:token"), &secret, true)
        .unwrap();
    assert!(client.secret(&own).unwrap() == secret);
}
