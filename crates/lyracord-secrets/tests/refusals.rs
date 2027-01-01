//! What a client can do beside the records of a regular one, call by call, in a real keyring.
#![cfg(target_os = "linux")]

mod support;

use std::collections::HashMap;

use lyracord_secrets::Proxy;
use support::{
    Bus, COLLECTION, Client, ITEM, LOGIN, PROPERTIES, REGULAR, SECRETS, SERVICE, SERVICE_PATH,
    attributes, client::Refused, message, path, write_regular,
};
use zbus::{Message, OwnedObjectPath, OwnedVariant, Variant};

const OWN: &str = "lyracord.libdiscord.storage.integrated";
const DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";
const INVALID: &str = "org.freedesktop.DBus.Error.InvalidArgs";
const NO_OBJECT: &str = "org.freedesktop.Secret.Error.NoSuchObject";

fn proxied(bus: &Bus) -> (Proxy, Client) {
    let proxy = Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap();
    let client = Client::connect(proxy.address());
    (proxy, client)
}

fn name<T: std::fmt::Debug>(result: Result<T, Refused>) -> String {
    result.unwrap_err().0
}

#[test]
fn a_known_path_of_a_regular_record_is_no_object() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let (_proxy, mut client) = proxied(&bus);
    let own = client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap();
    let session = client.session();
    let owner: String = {
        let reply = client.bus("GetNameOwner", &SECRETS).unwrap();
        reply.body().deserialize().unwrap()
    };
    for known in regular.keys() {
        let number = known.rsplit('/').next().unwrap();
        // The keyring reads _XX as one byte, so these are the same record.
        let written = [
            known.clone(),
            format!("/org/freedesktop/secrets/collection/_6cogin/{number}"),
            format!("/org/freedesktop/secrets/collection/login/_3{number}"),
            format!("/org/freedesktop/secrets/aliases/default/{number}"),
        ];
        for item in &written {
            for service in [SECRETS, "org.gnome.keyring", &owner] {
                let secret = (&session, &b""[..], &b"changed"[..], "text/plain");
                let label = (ITEM, "Label", Variant::from("changed"));
                let renamed = Variant::from(HashMap::from([("service", "changed")]));
                let results = [
                    client.call(service, item, ITEM, "GetSecret", &session),
                    client.call(service, item, ITEM, "SetSecret", &secret),
                    client.call(service, item, ITEM, "Delete", &()),
                    client.call(service, item, PROPERTIES, "Get", &(ITEM, "Attributes")),
                    client.call(service, item, PROPERTIES, "Get", &(ITEM, "Label")),
                    client.call(service, item, PROPERTIES, "GetAll", &ITEM),
                    client.call(service, item, PROPERTIES, "Set", &label),
                    client.call(
                        service,
                        item,
                        PROPERTIES,
                        "Set",
                        &(ITEM, "Attributes", renamed),
                    ),
                    client.call(service, SERVICE_PATH, SERVICE, "Unlock", &vec![path(item)]),
                    client.call(
                        service,
                        SERVICE_PATH,
                        SERVICE,
                        "GetSecrets",
                        &(vec![path(&own), path(item)], &session),
                    ),
                ];
                for (number, result) in results.into_iter().enumerate() {
                    assert_eq!(name(result), NO_OBJECT, "{item} {service} {number}");
                }
            }
        }
    }
    assert_eq!(client.secret(&own).unwrap(), b"own");
    assert_eq!(bus.client().records(REGULAR), regular);
}

#[test]
fn searches_and_lists_show_only_own_records() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let application = HashMap::from([("application", "a")]);
    let other = bus.client().create(&application, b"a", false).unwrap();
    let (_proxy, mut client) = proxied(&bus);
    let mine = [client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap()];
    for (wanted, found) in [
        (attributes(REGULAR, "1:token"), &mine[..]),
        (HashMap::from([("username", "1:token")]), &mine),
        (HashMap::from([("target", "default")]), &mine),
        (HashMap::new(), &mine),
        (HashMap::from([("username", "multi:1:token")]), &[]),
        (
            HashMap::from([("service", "com.discord.libdiscord.storage.another")]),
            &[],
        ),
        (application, &[]),
    ] {
        assert_eq!(client.search(&wanted).unwrap(), found, "{wanted:?}");
    }
    let only_mine = |items: Vec<OwnedObjectPath>| {
        assert_eq!(
            items.iter().map(|item| item.as_str()).collect::<Vec<_>>(),
            mine
        );
    };
    for collection in [LOGIN, "/org/freedesktop/secrets/aliases/default"] {
        let none = HashMap::<&str, &str>::new();
        let reply = client
            .call(SECRETS, collection, COLLECTION, "SearchItems", &none)
            .unwrap();
        only_mine(reply.body().deserialize().unwrap());
        only_mine(
            client
                .get(collection, COLLECTION, "Items")
                .unwrap()
                .try_into()
                .unwrap(),
        );
        let reply = client
            .call(SECRETS, collection, PROPERTIES, "GetAll", &COLLECTION)
            .unwrap();
        let mut properties: HashMap<String, OwnedVariant> = reply.body().deserialize().unwrap();
        only_mine(properties.remove("Items").unwrap().try_into().unwrap());
        assert!(properties.contains_key("Label") && properties.contains_key("Locked"));
    }
    assert_eq!(name(client.secret(&other)), NO_OBJECT);
    assert_eq!(name(client.item(&other, "Delete", &())), NO_OBJECT);
    assert_eq!(bus.client().secret(&other).unwrap(), b"a");
    assert_eq!(bus.client().records(REGULAR), regular);
}

/// The keyring replaces a record that has all given attributes, so a few could mean any record.
#[test]
fn only_a_record_with_the_name_of_the_client_can_be_written() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let (_proxy, mut client) = proxied(&bus);
    let own = client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap();
    for others in [
        HashMap::from([("username", "1:token")]),
        HashMap::from([("target", "default"), ("xdg:schema", "another")]),
        HashMap::from([("xdg:schema", "org.freedesktop.Secret.Generic")]),
        HashMap::from([("application", "chromium")]),
        attributes(OWN, "1:token"),
        attributes("com.discord.libdiscord.storage.another", "1:token"),
        HashMap::new(),
    ] {
        for replace in [true, false] {
            assert_eq!(
                name(client.create(&others, b"", replace)),
                DENIED,
                "{others:?}"
            );
        }
        let set = (ITEM, "Attributes", Variant::from(others.clone()));
        assert_eq!(
            name(client.call(SECRETS, &own, PROPERTIES, "Set", &set)),
            DENIED
        );
    }
    assert_eq!(client.secret(&own).unwrap(), b"own");
    assert_eq!(bus.client().records(REGULAR), regular);
}

#[test]
fn what_reaches_whole_collections_or_is_unknown_is_refused() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let (_proxy, mut client) = proxied(&bus);
    let own = client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap();
    let login = path(LOGIN);
    let no_label = HashMap::<&str, Variant<'_>>::new();
    let calls = [
        message(SECRETS, SERVICE_PATH, SERVICE, "Lock", &vec![login.clone()]),
        message(SECRETS, SERVICE_PATH, SERVICE, "Lock", &vec![path(&own)]),
        message(SECRETS, SERVICE_PATH, SERVICE, "LockService", &()),
        message(SECRETS, SERVICE_PATH, SERVICE, "Unlock", &vec![path("/")]),
        message(SECRETS, SERVICE_PATH, SERVICE, "ChangeLock", &login),
        message(
            SECRETS,
            SERVICE_PATH,
            SERVICE,
            "SetAlias",
            &("default", path("/")),
        ),
        message(
            SECRETS,
            SERVICE_PATH,
            SERVICE,
            "CreateCollection",
            &(no_label, "default"),
        ),
        message(SECRETS, LOGIN, COLLECTION, "Delete", &()),
        message(SECRETS, LOGIN, ITEM, "Delete", &()),
        message(SECRETS, SERVICE_PATH, SERVICE, "Unknown", &()),
        message(SECRETS, &format!("{own}/more"), ITEM, "Delete", &()),
        message(
            SECRETS,
            LOGIN,
            "org.freedesktop.DBus.Introspectable",
            "Introspect",
            &(),
        ),
        message(SECRETS, LOGIN, PROPERTIES, "Get", &("", "Items")),
        message(
            SECRETS,
            SERVICE_PATH,
            "org.gnome.keyring.InternalUnsupportedGuiltRiddenInterface",
            "ChangeWithPrompt",
            &login,
        ),
        // The keyring would look for an interface that has the method.
        Message::method_call(own.as_str(), "Delete")
            .destination(SECRETS)
            .build(&())
            .unwrap(),
    ];
    for call in calls {
        client.send(&call);
        assert_eq!(name(client.reply(&call)), DENIED, "{call}");
    }
    assert_eq!(client.secret(&own).unwrap(), b"own");
    assert_eq!(bus.client().records(REGULAR), regular);
}

#[test]
fn a_body_of_another_type_is_refused() {
    let bus = Bus::with_keyring();
    let (_proxy, mut client) = proxied(&bus);
    let own = client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap();
    let attributes_as = |value: Variant<'static>| {
        let name = "org.freedesktop.Secret.Item.Attributes";
        let secret = (path("/"), &b""[..], &b""[..], "");
        message(
            SECRETS,
            LOGIN,
            COLLECTION,
            "CreateItem",
            &(HashMap::from([(name, value)]), secret, true),
        )
    };
    let calls = [
        message(SECRETS, SERVICE_PATH, SERVICE, "SearchItems", &"service"),
        message(
            SECRETS,
            SERVICE_PATH,
            SERVICE,
            "SearchItems",
            &HashMap::from([("service", 1u32)]),
        ),
        message(SECRETS, SERVICE_PATH, SERVICE, "SearchItems", &()),
        message(SECRETS, &own, ITEM, "Delete", &"more"),
        message(
            SECRETS,
            &own,
            PROPERTIES,
            "Set",
            &(ITEM, "Attributes", Variant::from("text")),
        ),
        attributes_as(Variant::from("text")),
        attributes_as(Variant::from(HashMap::from([("service", 1u32)]))),
    ];
    for call in calls {
        client.send(&call);
        assert_eq!(name(client.reply(&call)), INVALID, "{call}");
    }
    assert_eq!(client.secret(&own).unwrap(), b"own");
}
