//! Broken and misleading bytes, of which none may reach the bus.
#![cfg(target_os = "linux")]

mod support;

use std::{
    io::{Read, Write},
    os::unix::net::UnixListener,
};

use lyracord_secrets::Proxy;
use support::{Bus, Client, message};

fn start(bus: &Bus) -> Proxy {
    Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap()
}

#[test]
fn broken_messages_end_only_their_connection() {
    let bus = Bus::start();
    let proxy = start(&bus);
    let mut healthy = Client::connect(proxy.address());
    let bus_name = "org.freedesktop.DBus";
    let good = message(bus_name, "/org/freedesktop/DBus", bus_name, "GetId", &());
    let good = good.data().bytes();
    let with = |changes: &[(usize, u8)]| {
        let mut bytes = good.to_vec();
        changes.iter().for_each(|(at, byte)| bytes[*at] = *byte);
        bytes
    };
    let broken = [
        b"no message, only text that is long enough".to_vec(),
        with(&[(0, b'x')]),
        // A body of 2 GiB, and header fields of 2 GiB.
        with(&[(7, 0x7f)]),
        with(&[(15, 0x7f)]),
        // A header whose fields end in the middle of one.
        with(&[(12, 9), (13, 0)]),
        // The first field again under the code of another.
        twice(good),
        // More file descriptors than there are.
        with_fd_count(good),
    ];
    for (number, bytes) in broken.iter().enumerate() {
        let mut client = Client::connect(proxy.address());
        client.stream.write_all(bytes).unwrap();
        assert!(client.ended(), "{number}");
        healthy.bus("GetId", &()).unwrap();
    }
}

/// A message with the same header field twice.
fn twice(good: &[u8]) -> Vec<u8> {
    let length = u32::from_le_bytes(good[12..16].try_into().unwrap()) as usize;
    let fields = &good[16..16 + length.next_multiple_of(8)];
    let mut bytes = good[..16].to_vec();
    bytes.extend([fields, fields].concat());
    let length = u32::try_from(fields.len() + length).unwrap();
    bytes[12..16].copy_from_slice(&length.to_le_bytes());
    bytes
}

fn with_fd_count(good: &[u8]) -> Vec<u8> {
    let length = u32::from_le_bytes(good[12..16].try_into().unwrap()) as usize;
    let mut bytes = good[..16 + length.next_multiple_of(8)].to_vec();
    bytes.extend([9, 1, b'u', 0, 1, 0, 0, 0]);
    let length = u32::try_from(length.next_multiple_of(8) + 8).unwrap();
    bytes[12..16].copy_from_slice(&length.to_le_bytes());
    bytes
}

#[test]
fn a_handshake_that_hides_messages_is_refused() {
    let bus = Bus::start();
    let proxy = start(&bus);
    let long = format!("\0AUTH {}", "0".repeat(20_000));
    for start in [
        "AUTH EXTERNAL 30\r\n",
        "\0BEGIN \r\n",
        "\0BEGIN\n\r\n",
        "\0AUTH EXTERNAL 30\nBEGIN\r\n",
        "\0HELLO\r\n",
        &long,
    ] {
        let mut stream = Client::open(proxy.address());
        stream.write_all(start.as_bytes()).unwrap();
        let mut rest = Vec::new();
        // The other end may have closed before it read everything.
        let _ = stream.read_to_end(&mut rest);
        assert!(!rest.starts_with(b"OK"), "{start:?}");
    }
    // The bus accepted nobody, so it would read what follows as lines and not as messages.
    for start in ["\0BEGIN\r\n", "\0AUTH UNKNOWN\r\nBEGIN\r\n"] {
        let mut stream = Client::open(proxy.address());
        stream.write_all(start.as_bytes()).unwrap();
        let mut rest = String::new();
        stream.read_to_string(&mut rest).unwrap();
        assert!(rest.is_empty() || rest.starts_with("REJECTED"), "{rest}");
    }
}

/// The real bus would refuse these as well. Here a bus that only records stands in for it.
#[test]
fn nothing_that_a_bus_could_read_differently_reaches_it() {
    let bus = Bus::start();
    let path = bus.folder.path().join("recorder");
    let recorder = UnixListener::bind(&path).unwrap();
    let address = format!("unix:path={}", path.display());
    let proxy = Proxy::start(&bus.proxy_folder(), &address).unwrap();
    drop(recorder.accept().unwrap());
    let connect = |lines: &str, answer: &str| {
        let mut client = Client::open(proxy.address());
        write!(client, "{lines}BEGIN\r\n").unwrap();
        let (mut recorded, _) = recorder.accept().unwrap();
        recorded.set_read_timeout(Some(support::PATIENCE)).unwrap();
        let mut seen = vec![0; lines.len()];
        recorded.read_exact(&mut seen).unwrap();
        assert_eq!(seen, lines.as_bytes());
        recorded.write_all(answer.as_bytes()).unwrap();
        (client, recorded)
    };

    let (_client, mut recorded) = connect("\0AUTH UNKNOWN\r\n", "REJECTED EXTERNAL\r\n");
    let mut rest = Vec::new();
    recorded.read_to_end(&mut rest).unwrap();
    assert!(rest.is_empty(), "the client began without being accepted");

    let (mut client, mut recorded) = connect("\0AUTH EXTERNAL 30\r\n", "OK 0\r\n");
    let bus_name = "org.freedesktop.DBus";
    let good = message(bus_name, "/org/freedesktop/DBus", bus_name, "GetId", &());
    client.write_all(&twice(good.data().bytes())).unwrap();
    recorded.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, b"BEGIN\r\n");
}
