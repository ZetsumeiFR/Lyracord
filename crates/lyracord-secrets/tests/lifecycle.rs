//! The start and the end of the proxy, and its socket.
#![cfg(target_os = "linux")]

mod support;

use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    process::Stdio,
};

use lyracord_secrets::{Proxy, StartError};
use support::{
    Bus, COLLECTION, Client, LOGIN, Process, REGULAR, SECRETS, attributes, message, mode, stand_in,
    write_regular,
};
use zbus::Variant;

fn start(bus: &Bus) -> Proxy {
    Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap()
}

#[test]
fn every_form_of_bus_address_works() {
    let bus = Bus::start();
    let gone = bus.folder.path().join("gone");
    let abstract_one = bus
        .addresses
        .split(';')
        .find(|address| address.contains("abstract"))
        .unwrap();
    let several = format!(
        "unix:path={};unixexec:path=/bin/false;{abstract_one}",
        gone.display()
    );
    for address in [&bus.address(), abstract_one, &bus.addresses, &several] {
        let proxy = Proxy::start(&bus.proxy_folder(), address).unwrap();
        Client::connect(proxy.address()).bus("GetId", &()).unwrap();
    }
    for address in [
        "",
        "unix:path=/nonexistent/bus",
        "autolaunch:",
        "tcp:host=localhost,port=1",
    ] {
        let result = Proxy::start(&bus.proxy_folder(), address);
        assert!(matches!(result, Err(StartError::Bus(_))), "{address}");
    }
}

#[test]
fn only_the_user_can_open_the_socket_and_none_is_left() {
    let bus = Bus::start();
    let folder = bus.proxy_folder();
    let entries = || {
        fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
    };
    let proxy = start(&bus);
    let second = start(&bus);
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(
        entries().count(),
        2,
        "a second proxy leaves the first alone"
    );
    entries().for_each(|socket| assert_eq!(mode(&socket), 0o600));
    let mut client = Client::connect(proxy.address());
    let mut other = Client::connect(second.address());
    drop(proxy);
    assert!(client.ended());
    other.bus("GetId", &()).unwrap();
    drop(second);
    assert!(other.ended());
    assert_eq!(entries().count(), 0);

    // A killed proxy leaves its socket, and the next one removes it, but no other file.
    drop(UnixListener::bind(folder.join("bus-1-0")).unwrap());
    fs::write(folder.join("bus-note"), "").unwrap();
    let proxy = start(&bus);
    assert_eq!(entries().count(), 2);
    drop(proxy);
    assert!(folder.join("bus-note").exists());
}

#[test]
fn a_folder_that_others_can_open_is_refused() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let bus = Bus::start();
    let open = bus.folder.path().join("open");
    fs::create_dir(&open).unwrap();
    fs::set_permissions(&open, fs::Permissions::from_mode(0o750)).unwrap();
    let private = bus.folder.path().join("private");
    fs::create_dir(&private).unwrap();
    fs::set_permissions(&private, fs::Permissions::from_mode(0o700)).unwrap();
    let link = bus.folder.path().join("link");
    symlink(&private, &link).unwrap();
    for folder in [open, link] {
        let result = Proxy::start(&folder, &bus.address());
        assert!(
            matches!(result, Err(StartError::Folder(_))),
            "{}",
            folder.display()
        );
    }
}

#[test]
fn the_end_of_the_bus_reaches_the_client() {
    let bus = Bus::start();
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    drop(bus);
    assert!(client.ended());
}

/// The proxy in a process of its own, as it can be killed.
fn separate(bus: &Bus) -> (Process, String) {
    let mut child = bus
        .command(stand_in())
        .args(["proxy", bus.proxy_folder().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut address = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut address)
        .unwrap();
    (Process(child), address.trim().to_owned())
}

#[test]
fn a_proxy_killed_during_a_write_changes_no_record() {
    let bus = Bus::with_keyring();
    let regular = write_regular(&bus);
    let (mut killed, address) = separate(&bus);
    let mut client = Client::connect(&address);
    let own = client
        .create(&attributes(REGULAR, "1:token"), b"before", true)
        .unwrap();
    let properties = HashMap::from([(
        "org.freedesktop.Secret.Item.Attributes",
        Variant::from(attributes(REGULAR, "1:token")),
    )]);
    let secret = (
        client.session(),
        &b""[..],
        vec![1u8; 4_000_000],
        "text/plain",
    );
    let write = message(
        SECRETS,
        LOGIN,
        COLLECTION,
        "CreateItem",
        &(properties, secret, true),
    );
    let bytes = write.data().bytes();
    client.stream.write_all(&bytes[..bytes.len() - 1]).unwrap();
    killed.0.kill().unwrap();
    assert!(client.ended());
    let mut keyring = bus.client();
    assert_eq!(keyring.records(REGULAR), regular);
    assert_eq!(keyring.secret(&own).unwrap(), b"before");

    let (_next, address) = separate(&bus);
    assert_eq!(
        fs::read_dir(bus.proxy_folder()).unwrap().count(),
        1,
        "the left socket is gone"
    );
    assert_eq!(Client::connect(&address).secret(&own).unwrap(), b"before");
}
