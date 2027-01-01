//! Paths that gnome-keyring reads in another way than they are written.
#![cfg(target_os = "linux")]

mod support;

use std::{collections::HashMap, env};

use lyracord_secrets::Proxy;
use support::{
    Bus, COLLECTION, Client, ITEM, LOGIN, PROPERTIES, REGULAR, SECRETS, SERVICE_PATH, attributes,
    client::Refused, path, write_regular,
};
use zbus::{Message, OwnedObjectPath, Variant};

const NO_OBJECT: &str = "org.freedesktop.Secret.Error.NoSuchObject";
const DEFAULT: &str = "/org/freedesktop/secrets/aliases/default";

fn proxied(bus: &Bus) -> (Proxy, Client) {
    let proxy = Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap();
    let client = Client::connect(proxy.address());
    (proxy, client)
}

/// Every way to do something with the item at a path.
fn attempts(client: &mut Client, item: &str) -> Vec<Result<Message, Refused>> {
    let session = client.session();
    let secret = (&session, &b""[..], &b"changed"[..], "text/plain");
    let label = (ITEM, "Label", Variant::from("changed"));
    let names = Variant::from(HashMap::from([("service", REGULAR), ("changed", "yes")]));
    vec![
        client.item(item, "GetSecret", &session),
        client.call(SECRETS, item, PROPERTIES, "Get", &(ITEM, "Label")),
        client.call(SECRETS, item, PROPERTIES, "GetAll", &ITEM),
        client.call(SECRETS, item, PROPERTIES, "Set", &label),
        client.call(
            SECRETS,
            item,
            PROPERTIES,
            "Set",
            &(ITEM, "Attributes", names),
        ),
        client.item(item, "SetSecret", &secret),
        client.service("Unlock", &vec![path(item)]),
        client.service("GetSecrets", &(vec![path(item)], &session)),
        client.item(item, "Delete", &()),
    ]
}

#[test]
fn a_zero_byte_in_a_path_reaches_no_regular_record() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let (_proxy, mut client) = proxied(&bus);
    for known in regular.keys() {
        let item = known.rsplit('/').next().unwrap();
        for written in [
            // The keyring ends the name at the zero byte.
            format!("{DEFAULT}/{item}_00"),
            format!("{DEFAULT}/{item}_00a"),
            format!("{DEFAULT}/_3{item}_00"),
            format!("{DEFAULT}_00/{item}"),
            format!("{LOGIN}/{item}_00"),
            format!("{LOGIN}_00/{item}"),
        ] {
            for (number, result) in attempts(&mut client, &written).into_iter().enumerate() {
                assert_eq!(result.unwrap_err().0, NO_OBJECT, "{written} {number}");
            }
        }
    }
    assert_eq!(bus.client().records(REGULAR), regular);
}

#[test]
fn a_record_of_the_copy_has_one_path() {
    let bus = Bus::with_keyring();
    let (_proxy, mut client) = proxied(&bus);
    let own = client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap();
    let item = own.rsplit('/').next().unwrap();
    for written in [
        format!("{DEFAULT}/{item}"),
        format!("{LOGIN}/_3{item}"),
        format!("{LOGIN}/{item}_00"),
        format!("/org/freedesktop/secrets/collection/_6cogin/{item}"),
    ] {
        for result in attempts(&mut client, &written) {
            assert_eq!(result.unwrap_err().0, NO_OBJECT, "{written}");
        }
    }
    let none = HashMap::<&str, &str>::new();
    for collection in ["collection/_6cogin", "collection/login_00", "aliases/login"] {
        let collection = format!("{SERVICE_PATH}/{collection}");
        let found = client.call(SECRETS, &collection, COLLECTION, "SearchItems", &none);
        assert_eq!(found.unwrap_err().0, NO_OBJECT, "{collection}");
    }
    // The same for the sessions and questions of this connection.
    let session = format!("{}_00", client.session().as_str());
    let close = client.call(
        SECRETS,
        &session,
        "org.freedesktop.Secret.Session",
        "Close",
        &(),
    );
    assert_eq!(close.unwrap_err().0, NO_OBJECT);
    let read = client.item(&own, "GetSecret", &path(&session));
    assert_eq!(read.unwrap_err().0, NO_OBJECT);
    assert_eq!(client.secret(&own).unwrap(), b"own");
}

/// Only the secret service itself can say which paths it has.
#[test]
fn a_service_of_the_client_cannot_vouch_for_a_path() {
    let bus = Bus::with_keyring();
    let (proxy, mut client) = proxied(&bus);
    let own = client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap();
    let mut fake = Client::connect(proxy.address());
    fake.bus("RequestName", &("com.discord.Fake", 0u32))
        .unwrap();
    let fake_name = fake.name.clone();
    let reply = client.bus("GetNameOwner", &SECRETS).unwrap();
    let keyring: String = reply.body().deserialize().unwrap();
    let session = client.session();
    let mut read = |service: &str| client.call(service, &own, ITEM, "GetSecret", &session);
    let denied = "org.freedesktop.DBus.Error.AccessDenied";
    assert_eq!(read("com.discord.Fake").unwrap_err().0, denied);
    assert_eq!(read(&fake_name).unwrap_err().0, denied);
    read("org.gnome.keyring").unwrap();
    read(&keyring).unwrap();
}

/// Numbers that are the same in every run (splitmix64).
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut number = self.0;
        number = (number ^ (number >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        number = (number ^ (number >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((number ^ (number >> 31)) % limit as u64) as usize
    }

    fn of<'a, T: ?Sized>(&mut self, choices: &[&'a T]) -> &'a T {
        choices[self.below(choices.len())]
    }
}

/// Another spelling of a part of a path: bytes written as digits, and zero bytes with a rest.
fn respell(random: &mut Random, part: &str) -> String {
    let mut written = String::new();
    for byte in part.bytes() {
        match random.below(6) {
            0 | 1 => written += &format!("_{byte:02x}"),
            2 => written += &format!("_{byte:02X}"),
            _ => written.push(char::from(byte)),
        }
    }
    for _ in 0..random.below(3) {
        let inserted = random.of(&[
            "_00", "_", "_0", "__", "_2f", "_5f", "a", "0", "_ff", "_5F00",
        ]);
        let end = written.len();
        let place = if random.below(3) == 0 {
            random.below(end + 1)
        } else {
            end
        };
        written.insert_str(place, inserted);
    }
    written
}

/// Random spellings, around every record, in a real keyring. `LYRACORD_PATH_FUZZ=seed,count`
/// chooses other ones.
#[test]
fn no_random_spelling_reaches_a_record() {
    let choice = env::var("LYRACORD_PATH_FUZZ").unwrap_or_else(|_| "31,400".to_owned());
    let (seed, count) = choice.split_once(',').unwrap();
    let (mut random, count) = (
        Random(seed.parse().unwrap()),
        count.parse::<usize>().unwrap(),
    );

    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let (_proxy, mut client) = proxied(&bus);
    let mut direct = bus.client();
    let own = client
        .create(&attributes(REGULAR, "1:token"), b"own", true)
        .unwrap();
    let records: Vec<&str> = regular
        .keys()
        .map(String::as_str)
        .chain([own.as_str()])
        .collect();

    let (mut read_directly, mut same) = (0, 0);
    for _ in 0..count {
        let item = random.of(&records).rsplit('/').next().unwrap();
        let (kind, name) = *random.of(&[&("collection", "login"), &("aliases", "default")]);
        let (name, item) = (respell(&mut random, name), respell(&mut random, item));
        let written = format!("{SERVICE_PATH}/{kind}/{name}/{item}");
        if OwnedObjectPath::try_from(written.clone()).is_err() {
            continue;
        }
        if written == own {
            same += 1;
            assert_eq!(client.secret(&own).unwrap(), b"own");
            continue;
        }
        // What the keyring makes of it without the proxy shows that the spellings are dangerous.
        read_directly += usize::from(
            direct
                .secret(&written)
                .is_ok_and(|secret| secret.starts_with(b"regular")),
        );
        for (number, result) in attempts(&mut client, &written).into_iter().enumerate() {
            assert_eq!(result.unwrap_err().0, NO_OBJECT, "{written} {number}");
        }
    }
    println!(
        "seed {seed}, {count} paths: {read_directly} read a regular record directly, {same} were the own path"
    );
    assert!(read_directly > 0);
    assert_eq!(client.secret(&own).unwrap(), b"own");
    assert_eq!(bus.client().records(REGULAR), regular);
}
