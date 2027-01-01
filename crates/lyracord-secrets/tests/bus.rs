//! What a client may ask the bus itself.
#![cfg(target_os = "linux")]

mod support;

use std::collections::HashMap;

use lyracord_secrets::Proxy;
use support::{Bus, Client, REGULAR, SECRETS, attributes, client::Refused};
use zbus::{Message, Variant};

const DENIED: &str = "org.freedesktop.DBus.Error.AccessDenied";
const BUS: &str = "org.freedesktop.DBus";
const BUS_PATH: &str = "/org/freedesktop/DBus";

fn proxied(bus: &Bus) -> (Proxy, Client) {
    let proxy = Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap();
    let client = Client::connect(proxy.address());
    (proxy, client)
}

fn name<T: std::fmt::Debug>(result: Result<T, Refused>) -> String {
    result.unwrap_err().0
}

#[test]
fn a_client_cannot_take_the_place_of_the_keyring() {
    // No keyring runs yet, so the name is free, and other programs start to store secrets.
    let bus = Bus::start();
    let (_proxy, mut client) = proxied(&bus);
    // Alone, in the queue, and as a replacement.
    for flags in 0..8u32 {
        for wanted in [
            SECRETS,
            "org.gnome.keyring",
            // Who owns this one gets the password of the keyring.
            "org.gnome.keyring.SystemPrompter",
            "org.kde.kwalletd6",
            "org.freedesktop.impl.portal.Secret",
            "org.freedesktop.portal.Desktop",
            "org.freedesktop.Notifications",
        ] {
            assert_eq!(
                name(client.bus("RequestName", &(wanted, flags))),
                DENIED,
                "{wanted}"
            );
            let owned = client.bus("NameHasOwner", &wanted).unwrap();
            assert!(!owned.body().deserialize::<bool>().unwrap(), "{wanted}");
        }
    }
    // The bus would take it without an interface, without a destination and at any path, too.
    let body = (SECRETS, 0u32);
    for call in [
        Message::method_call(BUS_PATH, "RequestName")
            .destination(BUS)
            .build(&body)
            .unwrap(),
        Message::method_call("/", "RequestName")
            .destination(BUS)
            .build(&body)
            .unwrap(),
        Message::method_call("/org/freedesktop/secrets", "RequestName")
            .destination(BUS)
            .build(&body)
            .unwrap(),
        Message::method_call(BUS_PATH, "RequestName")
            .interface(BUS)
            .build(&body)
            .unwrap(),
    ] {
        client.send(&call);
        assert_eq!(name(client.reply(&call)), DENIED, "{call}");
    }
    let unknown = "org.freedesktop.DBus.Error.ServiceUnknown";
    let other = bus.client().search(&attributes(REGULAR, "1:token"));
    assert_eq!(
        name(other),
        unknown,
        "another program would have reached the client"
    );
}

#[test]
fn ordinary_names_can_be_owned() {
    let bus = Bus::start();
    let (_proxy, mut client) = proxied(&bus);
    for wanted in [
        "org.mpris.MediaPlayer2.discord",
        "org.mpris.MediaPlayer2.chromium.instance1",
        "org.kde.StatusNotifierItem-1-1",
        "org.freedesktop.StatusNotifierItem-1-1",
        "com.discord.Discord",
    ] {
        let reply = client.bus("RequestName", &(wanted, 4u32)).unwrap();
        assert_eq!(reply.body().deserialize::<u32>().unwrap(), 1, "{wanted}");
        let owner = bus.client().bus("GetNameOwner", &wanted).unwrap();
        assert_eq!(owner.body().deserialize::<String>().unwrap(), client.name);
        let released = client.bus("ReleaseName", &wanted).unwrap();
        assert_eq!(released.body().deserialize::<u32>().unwrap(), 1, "{wanted}");
    }
}

#[test]
fn a_client_cannot_listen_to_others_or_change_the_bus() {
    let bus = Bus::start();
    let (_proxy, mut client) = proxied(&bus);
    for rule in ["type='method_call',eavesdrop='true'", "eavesdrop=true"] {
        assert_eq!(name(client.bus("AddMatch", &rule)), DENIED);
    }
    let environment = HashMap::from([("LD_PRELOAD", "/nowhere")]);
    assert_eq!(
        name(client.bus("UpdateActivationEnvironment", &environment)),
        DENIED
    );
    assert_eq!(name(client.bus("ReloadConfig", &())), DENIED);
    assert_eq!(name(client.bus("AnythingNew", &())), DENIED);
    let monitor = (Vec::<&str>::new(), 0u32);
    let interface = |last: &str| format!("{BUS}.{last}");
    let become_monitor = client.call(
        BUS,
        BUS_PATH,
        &interface("Monitoring"),
        "BecomeMonitor",
        &monitor,
    );
    assert_eq!(name(become_monitor), DENIED);
    let statistics = client.call(BUS, BUS_PATH, &interface("Debug.Stats"), "GetStats", &());
    assert_eq!(name(statistics), DENIED);
    let set = (BUS, "Features", Variant::from(""));
    assert_eq!(
        name(client.call(BUS, BUS_PATH, &interface("Properties"), "Set", &set)),
        DENIED
    );
}

#[test]
fn what_every_client_needs_from_the_bus_works() {
    let bus = Bus::start();
    let (_proxy, mut client) = proxied(&bus);
    let own = client.name.clone();
    client.watch("type='signal',member='NameOwnerChanged'");
    client
        .bus("RemoveMatch", &"type='signal',member='NameOwnerChanged'")
        .unwrap();
    for member in ["ListNames", "ListActivatableNames", "GetId"] {
        client.bus(member, &()).unwrap();
    }
    for member in [
        "NameHasOwner",
        "GetNameOwner",
        "ListQueuedOwners",
        "GetConnectionUnixUser",
        "GetConnectionUnixProcessID",
        "GetConnectionCredentials",
    ] {
        client.bus(member, &own).unwrap();
    }
    let unknown = client.bus("StartServiceByName", &("a.b", 0u32));
    assert_eq!(name(unknown), "org.freedesktop.DBus.Error.ServiceUnknown");
    let interface = |last: &str| format!("{BUS}.{last}");
    client
        .call(BUS, BUS_PATH, &interface("Peer"), "Ping", &())
        .unwrap();
    client
        .call(
            BUS,
            BUS_PATH,
            &interface("Introspectable"),
            "Introspect",
            &(),
        )
        .unwrap();
    client
        .call(BUS, BUS_PATH, &interface("Properties"), "GetAll", &BUS)
        .unwrap();
}
