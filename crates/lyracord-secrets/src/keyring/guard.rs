//! Which objects of the secret service the client may name, and questions of the proxy's own.

use std::{
    collections::{HashMap, HashSet},
    io,
    os::unix::net::SocketAddr,
    time::Duration,
};

use zbus::{DynamicType, OwnedObjectPath, OwnedVariant, message::Message as Built};

use super::{
    DESTINATIONS,
    names::{OWN, SERVICE},
    paths::{self, Place, place},
};
use crate::{
    address,
    ends::Ends,
    handshake,
    message::{Kind, Message},
    refusal::Refusal,
    stream::{Incoming, Outgoing},
    values,
};

/// How long the secret service may take. It answers these questions without asking the user.
const PATIENCE: Duration = Duration::from_secs(25);
const INTERFACE: &str = "org.freedesktop.Secret.Service";
/// The most sessions and prompts of one connection. Later ones are not known, and so refused.
const MOST_GIVEN: usize = 1024;
/// The most records that are remembered for signals. It is as many as one reply can list.
const MOST_KNOWN: usize = 16 * 1024;

/// Who answers for the secret service.
pub(crate) enum Found {
    /// gnome-keyring, and its connection.
    Gnome(String),
    Other,
    /// Nobody, and why the bus cannot start it.
    Missing(String),
}

/// Knows which objects the client may name. About records and collections it asks the service for
/// every message again, because other programs change them at any time, over a connection of its
/// own, which it opens when needed.
pub(crate) struct Guard<'a> {
    buses: &'a [SocketAddr],
    ends: &'a Ends,
    bus: Option<(Incoming, Outgoing)>,
    /// The own records that the service listed or made so far. They only tell which signals are about
    /// the client, because the service cannot tell that any more about a deleted record.
    known: HashSet<String>,
    /// The sessions and prompts that the service made for this connection.
    given: HashSet<String>,
}

impl<'a> Guard<'a> {
    pub(crate) fn new(buses: &'a [SocketAddr], ends: &'a Ends) -> Self {
        Self {
            buses,
            ends,
            bus: None,
            known: HashSet::new(),
            given: HashSet::new(),
        }
    }

    /// Lets a message pass only to or from gnome-keyring: one of its names, or its connection. Anyone
    /// else could vouch for any path, and with another keyring nothing here is proven.
    pub(super) fn is_service(&mut self, name: &str) -> Result<(), Refusal> {
        match self.keyring()? {
            Found::Gnome(owner) if DESTINATIONS.contains(&name) || owner == name => Ok(()),
            Found::Gnome(_) | Found::Other => Err(Refusal::denied()),
            Found::Missing(error) => Err(Refusal {
                name: error.into(),
                text: "the keyring is not usable",
            }),
        }
    }

    /// The secret service of this moment, which the bus starts if it can. Only gnome-keyring has both
    /// names.
    pub(crate) fn keyring(&mut self) -> Result<Found, Refusal> {
        let [secrets, gnome] = DESTINATIONS;
        let mut owner = self.owner(secrets)?;
        if owner.is_none() {
            let started = self.ask_bus("StartServiceByName", &(secrets, 0u32))?;
            if let Some(error) = started.error_name {
                return Ok(Found::Missing(error));
            }
            owner = self.owner(secrets)?;
        }
        Ok(match owner {
            Some(owner) if self.owner(gnome)?.as_ref() == Some(&owner) => Found::Gnome(owner),
            _ => Found::Other,
        })
    }

    fn owner(&mut self, name: &str) -> Result<Option<String>, Refusal> {
        let reply = self.ask_bus("GetNameOwner", &name)?;
        // Without an owner, the answer is an error.
        match reply.error_name {
            Some(_) => Ok(None),
            None => values::read(&reply).map(Some),
        }
    }

    fn ask_bus<B: serde::Serialize + DynamicType>(
        &mut self,
        member: &str,
        body: &B,
    ) -> Result<Message, Refusal> {
        let call = Built::method_call("/org/freedesktop/DBus", member)
            .destination("org.freedesktop.DBus")
            .interface("org.freedesktop.DBus")
            .build(body)
            .map_err(|_| Refusal::malformed())?;
        self.answer(&call)
    }

    /// Lets a path of the client pass only when it is, letter by letter,
    /// - the service itself or its default collection, whose paths the specification fixes,
    /// - a collection as the service lists it now,
    /// - a record as the service lists it now under the name of the copy, or
    /// - a session or prompt that the service gave to this connection.
    ///
    /// Any other path is no object for the client, even where the service would understand it.
    pub(super) fn accept(&mut self, service: &str, path: &str) -> Result<Place, Refusal> {
        let place = place(path);
        let is_known = match place {
            Place::Service => true,
            Place::Collection => {
                path == paths::DEFAULT
                    || self
                        .collections(service)?
                        .iter()
                        .any(|known| known.as_str() == path)
            }
            Place::Item => self.own(service)?.contains(path),
            Place::Session | Place::Prompt => self.given.contains(path),
            Place::Elsewhere => return Err(Refusal::denied()),
        };
        if is_known {
            Ok(place)
        } else {
            Err(Refusal::no_such_object())
        }
    }

    /// The records of the copy, locked ones included.
    pub(super) fn own(&mut self, service: &str) -> Result<HashSet<String>, Refusal> {
        let reply = self.ask(
            service,
            INTERFACE,
            "SearchItems",
            &HashMap::from([(SERVICE, OWN)]),
        )?;
        let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            values::read(&reply)?;
        let own: HashSet<String> = unlocked
            .iter()
            .chain(&locked)
            .map(ToString::to_string)
            .collect();
        own.iter().for_each(|path| self.note(path));
        Ok(own)
    }

    fn note(&mut self, path: &str) {
        if self.known.len() < MOST_KNOWN && !self.known.contains(path) {
            self.known.insert(path.to_owned());
        }
    }

    /// Whether a signal about a record is for the client: it is an own one, or was.
    pub(super) fn concerns(&mut self, service: &str, path: &str) -> bool {
        self.known.contains(path) || self.own(service).is_ok_and(|own| own.contains(path))
    }

    /// Forgets a record that is gone, and says whether it was an own one.
    pub(super) fn deleted(&mut self, path: &str) -> bool {
        self.known.remove(path)
    }

    /// Notes an object that the service made for the client.
    pub(super) fn made(&mut self, path: &str) {
        match place(path) {
            Place::Item => self.note(path),
            Place::Session | Place::Prompt if self.given.len() < MOST_GIVEN => {
                self.given.insert(path.to_owned());
            }
            _ => {}
        }
    }

    /// Forgets a session or prompt that is over.
    pub(super) fn ended(&mut self, path: &str) {
        self.given.remove(path);
    }

    /// Whether there is a default collection.
    pub(super) fn has_default(&mut self, service: &str) -> Result<bool, Refusal> {
        let reply = self.ask(service, INTERFACE, "ReadAlias", &"default")?;
        Ok(values::read::<OwnedObjectPath>(&reply)?.as_str() != "/")
    }

    fn collections(&mut self, service: &str) -> Result<Vec<OwnedObjectPath>, Refusal> {
        let property = (INTERFACE, "Collections");
        let reply = self.ask(service, "org.freedesktop.DBus.Properties", "Get", &property)?;
        let value: OwnedVariant = values::read(&reply)?;
        value.try_into().map_err(|_| Refusal::malformed())
    }

    fn ask<B: serde::Serialize + DynamicType>(
        &mut self,
        service: &str,
        interface: &str,
        member: &str,
        body: &B,
    ) -> Result<Message, Refusal> {
        let call = Built::method_call(paths::SERVICE, member)
            .destination(service)
            .interface(interface)
            .build(body)
            .map_err(|_| Refusal::malformed())?;
        let reply = self.answer(&call)?;
        // The client learns, for instance, that there is no secret service.
        match reply.error_name {
            Some(name) => Err(Refusal {
                name: name.into(),
                text: "the keyring is not usable",
            }),
            None => Ok(reply),
        }
    }

    fn answer(&mut self, call: &Built) -> Result<Message, Refusal> {
        self.exchange(call).map_err(|_| {
            // A late answer must not be taken for the next one.
            self.bus = None;
            Refusal::new(
                "org.freedesktop.DBus.Error.NoReply",
                "the keyring does not answer",
            )
        })
    }

    fn exchange(&mut self, call: &Built) -> io::Result<Message> {
        if self.bus.is_none() {
            self.bus = Some(self.connect()?);
        }
        let (incoming, outgoing) = self.bus.as_mut().ok_or(io::ErrorKind::NotConnected)?;
        question(incoming, outgoing, call)
    }

    fn connect(&self) -> io::Result<(Incoming, Outgoing)> {
        let stream = address::connect(self.buses)?;
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        self.ends.add(&stream)?;
        let outgoing = Outgoing::new(stream.try_clone()?);
        let mut incoming = Incoming::new(stream);

        let user = rustix::process::geteuid().as_raw().to_string();
        let user: String = user.bytes().map(|byte| format!("{byte:02x}")).collect();
        outgoing.send(format!("\0AUTH EXTERNAL {user}\r\n").as_bytes(), &[])?;
        if !handshake::line(&mut incoming)?.starts_with(b"OK ") {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        outgoing.send(b"BEGIN\r\n", &[])?;
        let hello = Built::method_call("/org/freedesktop/DBus", "Hello")
            .destination("org.freedesktop.DBus")
            .interface("org.freedesktop.DBus")
            .build(&())
            .map_err(|_| io::ErrorKind::InvalidInput)?;
        question(&mut incoming, &outgoing, &hello)?;
        Ok((incoming, outgoing))
    }
}

fn question(incoming: &mut Incoming, outgoing: &Outgoing, call: &Built) -> io::Result<Message> {
    outgoing.send(call.data().bytes(), &[])?;
    let serial = call.primary_header().serial_num().get();
    loop {
        let message = Message::read(incoming)?;
        if message.kind == Kind::Reply && message.reply_serial == Some(serial) {
            return Ok(message);
        }
    }
}
