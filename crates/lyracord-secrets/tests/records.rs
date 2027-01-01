//! The records of a client beside those of a regular Discord, with the libraries that clients use.
#![cfg(target_os = "linux")]

mod support;

use std::{io::Write, process::Stdio};

use lyracord_secrets::Proxy;
use support::{Bus, REGULAR, run, text, write_regular};

const OWN: &str = "lyracord.libdiscord.storage.integrated";

/// A client through the proxy sees what it sees alone, and the regular records stay as they are.
fn notices_nothing(version: &str, session: &str) {
    let alone = Bus::with_keyring();
    let expected = text(&run(
        &alone,
        &alone.address(),
        &[version, session, "everything"],
    ));

    let shared = Bus::with_keyring();
    let regular = write_regular(&shared);
    let proxy = Proxy::start(&shared.proxy_folder(), &shared.address()).unwrap();
    let seen = text(&run(
        &shared,
        proxy.address(),
        &[version, session, "everything"],
    ));

    assert_eq!(seen, expected);
    assert!(expected.contains("third"), "{expected}");
    let mut keyring = shared.client();
    assert_eq!(keyring.records(REGULAR), regular);
    assert_eq!(keyring.records(OWN).len(), 1, "multi:1:grants is left");
}

#[test]
fn oo7_06_encrypted_notices_nothing() {
    notices_nothing("0.6", "encrypted");
}

#[test]
fn oo7_06_plain_notices_nothing() {
    notices_nothing("0.6", "plain");
}

#[test]
fn oo7_07_encrypted_notices_nothing() {
    notices_nothing("0.7", "encrypted");
}

#[test]
fn oo7_07_plain_notices_nothing() {
    notices_nothing("0.7", "plain");
}

#[test]
fn a_record_survives_the_end_of_the_proxy() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    for secret in ["first", "second"] {
        let proxy = Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap();
        text(&run(
            &bus,
            proxy.address(),
            &["0.7", "encrypted", "store", "1:token", secret],
        ));
        drop(proxy);
        let proxy = Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap();
        let read = text(&run(
            &bus,
            proxy.address(),
            &["0.6", "encrypted", "read", "1:token"],
        ));
        assert_eq!(read.lines().count(), 1);
        assert!(read.contains(secret) && read.contains(REGULAR), "{read}");
    }
    assert_eq!(bus.client().records(REGULAR), regular);
}

#[test]
fn oo7_cannot_lock_or_delete_the_collection() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let proxy = Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap();
    for command in ["lock", "delete-collection"] {
        let output = run(&bus, proxy.address(), &["0.7", "encrypted", command]);
        assert!(!output.status.success(), "{command}");
        assert_eq!(bus.client().records(REGULAR), regular);
    }
}

#[test]
fn secret_tool_reaches_only_the_records_of_its_own() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let proxy = Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap();
    let tool = |arguments: &[&str], input: &str| {
        let mut child = bus
            .command("secret-tool")
            .env("DBUS_SESSION_BUS_ADDRESS", proxy.address())
            .args(arguments)
            .args(["service", REGULAR, "username", "1:token"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    };
    assert!(
        !tool(&["lookup"], "").status.success(),
        "the regular record was found"
    );
    text(&tool(&["store", "--label=Discord"], "from the tool"));
    assert_eq!(text(&tool(&["lookup"], "")), "from the tool");
    let found = tool(&["search", "--all"], "");
    let listing = text(&found) + &String::from_utf8_lossy(&found.stderr);
    assert!(
        listing.contains(REGULAR) && !listing.contains("lyracord"),
        "{listing}"
    );
    assert_eq!(bus.client().records(OWN).len(), 1);
    text(&tool(&["clear"], ""));
    assert!(!tool(&["lookup"], "").status.success());
    assert_eq!(bus.client().records(OWN).len(), 0);
    assert_eq!(bus.client().records(REGULAR), regular);
}
