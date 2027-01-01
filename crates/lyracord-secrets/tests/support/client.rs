//! A bare client that shows every byte.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    io::{IoSlice, IoSliceMut, Read, Write},
    mem::MaybeUninit,
    os::{
        fd::{AsFd, OwnedFd},
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixStream},
    },
};

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use zbus::{
    Message, OwnedObjectPath, OwnedVariant, Variant,
    message::{PrimaryHeader, Type},
};

use super::{
    COLLECTION, ITEM, LOGIN, PATIENCE, PROPERTIES, SECRETS, SERVICE, SERVICE_PATH, message,
    serde_body,
};

/// The name and text of an error reply.
#[derive(Debug, PartialEq)]
pub struct Refused(pub String, pub String);

/// A client that shows every byte.
pub struct Client {
    pub stream: UnixStream,
    fds: VecDeque<OwnedFd>,
    signals: VecDeque<Message>,
    pub name: String,
    session: Option<OwnedObjectPath>,
}

impl Client {
    pub fn open(address: &str) -> UnixStream {
        let address = address.split([';', ',']).next().unwrap();
        let stream = match address.strip_prefix("unix:abstract=") {
            Some(name) => {
                UnixStream::connect_addr(&SocketAddr::from_abstract_name(name).unwrap()).unwrap()
            }
            None => UnixStream::connect(address.strip_prefix("unix:path=").unwrap()).unwrap(),
        };
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.set_write_timeout(Some(PATIENCE)).unwrap();
        stream
    }

    pub fn connect(address: &str) -> Self {
        let mut stream = Self::open(address);
        let uid: String = rustix::process::getuid()
            .as_raw()
            .to_string()
            .bytes()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        // All of it at once, as zbus does.
        write!(
            stream,
            "\0AUTH EXTERNAL {uid}\r\nNEGOTIATE_UNIX_FD\r\nBEGIN\r\n"
        )
        .unwrap();
        for expected in ["OK ", "AGREE_UNIX_FD"] {
            let line = Self::line(&mut stream);
            assert!(line.starts_with(expected), "{line}");
        }
        let mut client = Self {
            stream,
            fds: VecDeque::new(),
            signals: VecDeque::new(),
            name: String::new(),
            session: None,
        };
        client.name = client
            .bus("Hello", &())
            .unwrap()
            .body()
            .deserialize()
            .unwrap();
        client
    }

    pub fn line(stream: &mut UnixStream) -> String {
        let mut line = Vec::new();
        while !line.ends_with(b"\r\n") {
            let mut byte = [0];
            stream.read_exact(&mut byte).unwrap();
            line.push(byte[0]);
        }
        String::from_utf8(line).unwrap()
    }

    pub fn send(&mut self, message: &Message) {
        let fds: Vec<_> = message.data().fds().iter().map(AsFd::as_fd).collect();
        self.send_bytes(message.data().bytes(), &fds);
    }

    pub fn send_bytes(&mut self, bytes: &[u8], fds: &[std::os::fd::BorrowedFd<'_>]) {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(16))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        if !fds.is_empty() {
            assert!(control.push(SendAncillaryMessage::ScmRights(fds)));
        }
        let sent = sendmsg(
            &self.stream,
            &[IoSlice::new(bytes)],
            &mut control,
            SendFlags::NOSIGNAL,
        );
        self.stream.write_all(&bytes[sent.unwrap()..]).unwrap();
    }

    fn read(&mut self, buffer: &mut [u8]) {
        let mut done = 0;
        while done < buffer.len() {
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(16))];
            let mut control = RecvAncillaryBuffer::new(&mut space);
            let mut data = [IoSliceMut::new(&mut buffer[done..])];
            let flags = RecvFlags::CMSG_CLOEXEC;
            let received = match recvmsg(&self.stream, &mut data, &mut control, flags) {
                Err(rustix::io::Errno::INTR) => continue,
                received => received.unwrap(),
            };
            for message in control.drain() {
                if let RecvAncillaryMessage::ScmRights(fds) = message {
                    self.fds.extend(fds);
                }
            }
            assert_ne!(received.bytes, 0, "the connection ended");
            done += received.bytes;
        }
    }

    pub fn next(&mut self) -> Message {
        let mut bytes = vec![0; 16];
        self.read(&mut bytes);
        let (_, length) = PrimaryHeader::parse_with_len(&bytes).unwrap();
        bytes.resize(length, 0);
        self.read(&mut bytes[16..]);
        let mut fds = self.fds.drain(..).collect();
        let message = Message::from_parts(bytes, &mut fds).unwrap();
        self.fds.extend(fds);
        message
    }

    /// Whether the other side closed the connection. Waits for it.
    pub fn ended(&mut self) -> bool {
        let mut rest = Vec::new();
        match self.stream.read_to_end(&mut rest) {
            Ok(_) => true,
            Err(error) => error.kind() == std::io::ErrorKind::ConnectionReset,
        }
    }

    /// The reply to a message that was sent.
    pub fn reply(&mut self, call: &Message) -> Result<Message, Refused> {
        loop {
            let message = self.next();
            let header = message.header();
            if message.message_type() == Type::Signal {
                self.signals.push_back(message);
            } else if header.reply_serial() == Some(call.primary_header().serial_num()) {
                return match header.error_name() {
                    Some(name) => {
                        let text = message.body().deserialize().unwrap_or_default();
                        Err(Refused(name.to_string(), text))
                    }
                    None => Ok(message),
                };
            }
        }
    }

    pub fn signal(&mut self, member: &str) -> Message {
        let is_it = |message: &Message| {
            message.message_type() == Type::Signal
                && message
                    .header()
                    .member()
                    .is_some_and(|name| name.as_str() == member)
        };
        if let Some(position) = self.signals.iter().position(is_it) {
            return self.signals.remove(position).unwrap();
        }
        loop {
            let message = self.next();
            if is_it(&message) {
                return message;
            }
        }
    }

    /// The signals that arrived before a reply that the bus gives now.
    pub fn signals_so_far(&mut self) -> Vec<Message> {
        self.bus("GetId", &()).unwrap();
        self.signals.drain(..).collect()
    }

    pub fn call<B: serde_body::Body>(
        &mut self,
        destination: &str,
        path: &str,
        interface: &str,
        member: &str,
        body: &B,
    ) -> Result<Message, Refused> {
        let call = message(destination, path, interface, member, body);
        self.send(&call);
        self.reply(&call)
    }

    pub fn bus<B: serde_body::Body>(&mut self, member: &str, body: &B) -> Result<Message, Refused> {
        let bus = "org.freedesktop.DBus";
        self.call(bus, "/org/freedesktop/DBus", bus, member, body)
    }

    pub fn watch(&mut self, rule: &str) {
        self.bus("AddMatch", &rule).unwrap();
    }

    pub fn service<B: serde_body::Body>(
        &mut self,
        member: &str,
        body: &B,
    ) -> Result<Message, Refused> {
        self.call(SECRETS, SERVICE_PATH, SERVICE, member, body)
    }

    pub fn item<B: serde_body::Body>(
        &mut self,
        item: &str,
        member: &str,
        body: &B,
    ) -> Result<Message, Refused> {
        self.call(SECRETS, item, ITEM, member, body)
    }

    pub fn get(
        &mut self,
        path: &str,
        interface: &str,
        name: &str,
    ) -> Result<OwnedVariant, Refused> {
        let reply = self.call(SECRETS, path, PROPERTIES, "Get", &(interface, name))?;
        Ok(reply.body().deserialize().unwrap())
    }

    /// A plain secret session.
    pub fn session(&mut self) -> OwnedObjectPath {
        if self.session.is_none() {
            let reply = self
                .service("OpenSession", &("plain", Variant::from("")))
                .unwrap();
            let (_, session): (OwnedVariant, OwnedObjectPath) = reply.body().deserialize().unwrap();
            self.session = Some(session);
        }
        self.session.clone().unwrap()
    }

    pub fn create(
        &mut self,
        attributes: &HashMap<&str, &str>,
        secret: &[u8],
        replace: bool,
    ) -> Result<String, Refused> {
        let properties = HashMap::from([
            (
                "org.freedesktop.Secret.Item.Label",
                Variant::from("Discord"),
            ),
            (
                "org.freedesktop.Secret.Item.Attributes",
                Variant::from(attributes.clone()),
            ),
        ]);
        let value = (self.session(), &b""[..], secret, "text/plain");
        let body = (properties, value, replace);
        let reply = self.call(SECRETS, LOGIN, COLLECTION, "CreateItem", &body)?;
        let (item, _): (OwnedObjectPath, OwnedObjectPath) = reply.body().deserialize().unwrap();
        Ok(item.to_string())
    }

    pub fn search(&mut self, attributes: &HashMap<&str, &str>) -> Result<Vec<String>, Refused> {
        let reply = self.service("SearchItems", attributes)?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            reply.body().deserialize().unwrap();
        Ok(unlocked
            .iter()
            .chain(&locked)
            .map(ToString::to_string)
            .collect())
    }

    pub fn secret(&mut self, item: &str) -> Result<Vec<u8>, Refused> {
        let session = self.session();
        let reply = self.item(item, "GetSecret", &session)?;
        let (_, _, secret, _): (OwnedObjectPath, Vec<u8>, Vec<u8>, String) =
            reply.body().deserialize().unwrap();
        Ok(secret)
    }

    /// Everything that the keyring knows about the records of a service.
    pub fn records(&mut self, service: &str) -> BTreeMap<String, (String, Vec<u8>)> {
        // gnome-keyring now and then does not know SearchItems yet when it is the first call of a connection.
        self.session();
        let items = self.search(&HashMap::from([("service", service)])).unwrap();
        items
            .into_iter()
            .map(|item| {
                let reply = self
                    .call(SECRETS, &item, PROPERTIES, "GetAll", &ITEM)
                    .unwrap();
                let properties: BTreeMap<String, OwnedVariant> =
                    reply.body().deserialize().unwrap();
                let attributes =
                    HashMap::<String, String>::try_from(properties["Attributes"].clone());
                let attributes: BTreeMap<_, _> = attributes.unwrap().into_iter().collect();
                let rest: BTreeMap<_, _> = properties
                    .iter()
                    .filter(|(name, _)| *name != "Attributes")
                    .collect();
                let secret = self.secret(&item).unwrap();
                (item, (format!("{attributes:?} {rest:?}"), secret))
            })
            .collect()
    }
}
