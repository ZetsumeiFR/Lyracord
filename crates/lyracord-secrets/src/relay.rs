//! One connection of the client, with one of its own to the bus.

use std::{
    collections::HashMap,
    io,
    os::unix::net::{SocketAddr, UnixStream},
    sync::{Mutex, PoisonError, mpsc},
    thread,
};

use crate::{
    address, bus,
    ends::Ends,
    handshake,
    keyring::{self, Guard, Reply},
    lane::Lane,
    message::{self, Kind, Message},
    refusal::Refusal,
    stream::{Incoming, Outgoing},
};

/// The most calls to the secret service that wait for a reply.
const MOST_CALLS: usize = 4096;

/// A call that waits for its reply: whom it went to, and what the reply holds.
struct Call {
    destination: String,
    reply: Reply,
}

struct Relay {
    client: Outgoing,
    bus: Outgoing,
    lane: Lane,
    /// By serial number.
    calls: Mutex<HashMap<u32, Call>>,
}

/// Passes messages on until one side closes the connection, or until the ends are closed.
pub(crate) fn run(client: UnixStream, buses: &[SocketAddr], ends: &Ends) -> io::Result<()> {
    let bus = address::connect(buses)?;
    ends.add(&client)?;
    ends.add(&bus)?;
    let relay = Relay {
        client: Outgoing::new(client.try_clone()?),
        bus: Outgoing::new(bus.try_clone()?),
        lane: Lane::new(),
        calls: Mutex::default(),
    };
    let (answer, answers) = mpsc::channel();
    thread::scope(|scope| {
        let started = thread::Builder::new().spawn_scoped(scope, || {
            let _ = relay.pass_to_client(&mut Incoming::new(bus), answer);
            relay.lane.end();
        });
        let started = started.and_then(|_| {
            thread::Builder::new().spawn_scoped(scope, || {
                relay.keyring(Guard::new(buses, ends));
                relay.lane.end();
                ends.close();
            })
        });
        if started.is_ok() {
            // However it ends, the client is gone or has to go. What it asked for before is done.
            let _ = relay.pass_to_bus(&mut Incoming::new(client), &answers);
        } else {
            ends.close();
        }
        relay.lane.end();
        started.map(|_| ())
    })
}

impl Relay {
    fn pass_to_bus(&self, client: &mut Incoming, answers: &mpsc::Receiver<bool>) -> io::Result<()> {
        handshake::from_client(client, &self.bus, answers)?;
        loop {
            let message = Message::read(client)?;
            if keyring::concerns(&message) {
                self.lane.push(message);
            } else if let Err(refusal) = bus::check(&message) {
                self.refuse(&message, &refusal)?;
            } else {
                message.send(&self.bus)?;
            }
        }
    }

    fn pass_to_client(&self, bus: &mut Incoming, answers: mpsc::Sender<bool>) -> io::Result<()> {
        handshake::from_bus(bus, &self.client, &answers)?;
        // Without it, a client that never begins would wait for ever after the end of the bus.
        drop(answers);
        loop {
            let message = Message::read(bus)?;
            let concerned = match message.kind {
                Kind::Reply => message
                    .reply_serial
                    .is_some_and(|serial| self.waits_for(serial)),
                Kind::Signal => keyring::concerns(&message),
                Kind::Call | Kind::Unknown => false,
            };
            if concerned {
                self.lane.push(message);
            } else {
                message.send(&self.client)?;
            }
        }
    }

    fn calls(&self) -> std::sync::MutexGuard<'_, HashMap<u32, Call>> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn waits_for(&self, serial: u32) -> bool {
        self.calls().contains_key(&serial)
    }

    /// Handles the messages to and from the secret service, in their order.
    fn keyring(&self, mut guard: Guard<'_>) {
        while let Some(message) = self.lane.next() {
            let done = match message.kind {
                Kind::Call => self.request(message, &mut guard),
                Kind::Reply => self.reply(message, &mut guard),
                // The client has no signal for the secret service.
                Kind::Signal if message.sender.is_some() => {
                    match keyring::signal(message, &mut guard) {
                        Some(signal) => signal.send(&self.client),
                        None => Ok(()),
                    }
                }
                Kind::Signal | Kind::Unknown => Ok(()),
            };
            if done.is_err() {
                return;
            }
        }
    }

    fn request(&self, message: Message, guard: &mut Guard<'_>) -> io::Result<()> {
        let (serial, expects_reply) = (message.serial, message.expects_reply);
        let refuse = |refusal: &Refusal| match expects_reply {
            true => self.error(serial, refusal),
            false => Ok(()),
        };
        {
            let calls = self.calls();
            if calls.len() >= MOST_CALLS || calls.contains_key(&serial) {
                drop(calls);
                return refuse(&Refusal::too_many());
            }
        }
        let Some(destination) = message.destination.clone() else {
            return refuse(&Refusal::denied());
        };
        match keyring::request(message, &destination, guard) {
            Ok((message, reply)) => {
                if expects_reply {
                    self.calls().insert(serial, Call { destination, reply });
                }
                message.send(&self.bus)
            }
            Err(refusal) => refuse(&refusal),
        }
    }

    fn reply(&self, message: Message, guard: &mut Guard<'_>) -> io::Result<()> {
        let call = message
            .reply_serial
            .and_then(|serial| self.calls().remove(&serial));
        let (Some(serial), Some(call)) = (message.reply_serial, call) else {
            return Ok(());
        };
        if message.error_name.is_some() {
            return message.send(&self.client);
        }
        match keyring::reply(message, call.reply, &call.destination, guard) {
            Ok(message) => message.send(&self.client),
            Err(refusal) => self.error(serial, &refusal),
        }
    }

    fn refuse(&self, message: &Message, refusal: &Refusal) -> io::Result<()> {
        match message.expects_reply {
            true => self.error(message.serial, refusal),
            false => Ok(()),
        }
    }

    fn error(&self, serial: u32, refusal: &Refusal) -> io::Result<()> {
        let error = message::error(serial, &refusal.name, refusal.text);
        let error = error.map_err(|_| io::ErrorKind::InvalidData)?;
        self.client.send(error.data().bytes(), &[])
    }
}
