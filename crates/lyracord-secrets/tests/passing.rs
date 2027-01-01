//! Everything else passes unchanged, and a broken connection ends alone.
#![cfg(target_os = "linux")]

mod support;

use std::{
    collections::HashMap,
    fs,
    io::{Read, Seek, Write},
    ops::ControlFlow,
    os::fd::AsFd,
    sync::mpsc,
};

use lyracord_secrets::Proxy;
use support::{Bus, Client, answer, message, path, serve};
use zbus::{
    Message, OwnedObjectPath, OwnedVariant, Variant,
    wire::{Endian, Fd},
};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const CHOOSER: &str = "org.freedesktop.portal.FileChooser";
const REQUEST: &str = "/org/freedesktop/portal/desktop/request/1_1/t";

fn start(bus: &Bus) -> Proxy {
    Proxy::start(&bus.proxy_folder(), &bus.address()).unwrap()
}

/// A portal that reads the file it gets, answers, and sends the result as a signal. It also says
/// which bytes it received.
fn portal(bus: &Bus) -> mpsc::Receiver<(Vec<u8>, String)> {
    let (report, reports) = mpsc::channel();
    serve(bus, PORTAL, move |service, call| {
        let mut content = String::new();
        if let [file] = call.data().fds() {
            let mut file = fs::File::from(file.as_fd().try_clone_to_owned().unwrap());
            file.rewind().unwrap();
            file.read_to_string(&mut content).unwrap();
        }
        report
            .send((call.body().data().bytes().to_vec(), content))
            .unwrap();
        answer(service, call, &path(REQUEST));
        let signal = Message::signal(REQUEST, "org.freedesktop.portal.Request", "Response")
            .destination(call.header().sender().unwrap().to_string())
            .build(&(0u32, HashMap::from([("uris", Variant::from("file:///a"))])))
            .unwrap();
        service.send(&signal);
        ControlFlow::Continue(())
    });
    reports
}

#[test]
fn a_file_and_a_signal_pass_through_in_both_byte_orders() {
    let bus = Bus::start();
    let reports = portal(&bus);
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    client.watch("type='signal',interface='org.freedesktop.portal.Request'");
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(b"chosen").unwrap();
    for endian in [Endian::Little, Endian::Big] {
        let call = Message::method_call(PORTAL_PATH, "OpenFile")
            .destination(PORTAL)
            .interface(CHOOSER)
            .endian(endian)
            .build(&("parent", "title", Fd::from(&file)))
            .unwrap();
        client.send(&call);
        let handle: OwnedObjectPath = client.reply(&call).unwrap().body().deserialize().unwrap();
        assert_eq!(handle, path(REQUEST));
        let (body, content) = reports.recv().unwrap();
        assert_eq!(body, call.body().data().bytes());
        assert_eq!(content, "chosen");
        let response = client.signal("Response");
        let (code, results): (u32, HashMap<String, OwnedVariant>) =
            response.body().deserialize().unwrap();
        assert_eq!(code, 0);
        assert_eq!(
            results["uris"],
            Variant::from("file:///a").try_into().unwrap()
        );
    }
}

#[test]
fn a_large_message_carries_its_file_once() {
    let bus = Bus::start();
    let (report, reports) = mpsc::channel();
    serve(&bus, PORTAL, move |service, call| {
        let (body, _): (Vec<u8>, Fd<'_>) = call.body().deserialize().unwrap();
        report.send((body.len(), call.data().fds().len())).unwrap();
        answer(service, call, &());
        ControlFlow::Continue(())
    });
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    let file = tempfile::tempfile().unwrap();
    for _ in 0..2 {
        let body = (vec![7u8; 3_000_000], Fd::from(&file));
        let call = message(PORTAL, PORTAL_PATH, CHOOSER, "Large", &body);
        client.send(&call);
        client.reply(&call).unwrap();
        assert_eq!(reports.recv().unwrap(), (3_000_000, 1));
    }
}

/// The desktop calls the client here, by a name that the client owns and by that of its connection.
#[test]
fn media_keys_and_the_tray_reach_the_client() {
    let bus = Bus::start();
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    for (name, path, interface) in [
        (
            "org.mpris.MediaPlayer2.discord",
            "/org/mpris/MediaPlayer2",
            "org.mpris.MediaPlayer2.Player",
        ),
        (
            "org.kde.StatusNotifierItem-1-1",
            "/StatusNotifierItem",
            "org.kde.StatusNotifierItem",
        ),
    ] {
        client.bus("RequestName", &(name, 4u32)).unwrap();
        let mut desktop = bus.client();
        for destination in [name, &client.name.clone()] {
            let call = message(destination, path, interface, "Activate", &(1i32, 2i32));
            desktop.send(&call);
            let arrived = loop {
                let message = client.next();
                if message.message_type() == zbus::message::Type::MethodCall {
                    break message;
                }
            };
            assert_eq!(arrived.header().sender().unwrap().as_str(), desktop.name);
            let position: (i32, i32) = arrived.body().deserialize().unwrap();
            assert_eq!(position, (1, 2));
            answer(&mut client, &arrived, &"done");
            let answered: String = desktop.reply(&call).unwrap().body().deserialize().unwrap();
            assert_eq!(answered, "done");
        }
    }
}

#[test]
fn a_notification_passes_through() {
    let bus = Bus::start();
    let (report, reports) = mpsc::channel();
    serve(
        &bus,
        "org.freedesktop.Notifications",
        move |service, call| {
            report.send(call.body().data().bytes().to_vec()).unwrap();
            answer(service, call, &7u32);
            ControlFlow::Continue(())
        },
    );
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    let hints = HashMap::from([("urgency", Variant::from(1u8))]);
    let body = (
        "app",
        0u32,
        "icon",
        "title",
        "text",
        vec!["default", "Open"],
        hints,
        -1i32,
    );
    let name = "org.freedesktop.Notifications";
    let call = message(
        name,
        "/org/freedesktop/Notifications",
        name,
        "Notify",
        &body,
    );
    client.send(&call);
    assert_eq!(
        client
            .reply(&call)
            .unwrap()
            .body()
            .deserialize::<u32>()
            .unwrap(),
        7
    );
    assert_eq!(reports.recv().unwrap(), call.body().data().bytes());
}

#[test]
fn a_long_message_arrives_byte_by_byte() {
    let bus = Bus::start();
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    let bus_name = "org.freedesktop.DBus";
    let name = "a".repeat(8000);
    let call = message(
        bus_name,
        "/org/freedesktop/DBus",
        bus_name,
        "NameHasOwner",
        &name,
    );
    for byte in call.data().bytes() {
        client.stream.write_all(&[*byte]).unwrap();
    }
    // The bus knows that no name is that long. What counts is that it got all of it.
    let owned: bool = client.reply(&call).unwrap().body().deserialize().unwrap();
    assert!(!owned);
}

#[test]
fn messages_arrive_in_pieces_and_several_at_once() {
    let bus = Bus::start();
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    let bus_name = "org.freedesktop.DBus";
    let call = || message(bus_name, "/org/freedesktop/DBus", bus_name, "GetId", &());
    let single = call();
    for byte in single.data().bytes() {
        client.stream.write_all(&[*byte]).unwrap();
    }
    client.reply(&single).unwrap();
    let calls: Vec<Message> = (0..200).map(|_| call()).collect();
    let all: Vec<u8> = calls
        .iter()
        .flat_map(|call| call.data().bytes().to_vec())
        .collect();
    client.stream.write_all(&all).unwrap();
    for call in &calls {
        client.reply(call).unwrap();
    }
}

#[test]
fn a_large_message_passes_in_both_directions() {
    let bus = Bus::start();
    serve(&bus, PORTAL, |service, call| {
        let body: Vec<u8> = call.body().deserialize().unwrap();
        answer(service, call, &body);
        ControlFlow::Continue(())
    });
    let proxy = start(&bus);
    let mut client = Client::connect(proxy.address());
    let body: Vec<u8> = (0..3_000_000u32)
        .map(|number| (number % 251) as u8)
        .collect();
    let reply = client
        .call(PORTAL, PORTAL_PATH, CHOOSER, "Echo", &body)
        .unwrap();
    assert!(reply.body().deserialize::<Vec<u8>>().unwrap() == body);
}

#[test]
fn a_client_that_reads_nothing_holds_up_no_other() {
    let bus = Bus::start();
    let proxy = start(&bus);
    let mut lazy = Client::connect(proxy.address());
    lazy.stream.set_nonblocking(true).unwrap();
    let bus_name = "org.freedesktop.DBus";
    let call = message(
        bus_name,
        "/org/freedesktop/DBus",
        bus_name,
        "ListNames",
        &(),
    );
    // Until nothing more fits into the sockets, because the answers fill them.
    while lazy.stream.write_all(call.data().bytes()).is_ok() {}
    for _ in 0..3 {
        Client::connect(proxy.address()).bus("GetId", &()).unwrap();
    }
}
