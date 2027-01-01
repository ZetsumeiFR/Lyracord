//! One message, of which only the header is read.

use std::{io, num::NonZeroU32, os::fd::OwnedFd};

use zbus::{
    Signature, Variant,
    wire::{
        Endian,
        serialized::{Context, Data},
    },
};
use zeroize::Zeroizing;

use crate::stream::{Incoming, Outgoing};

/// The limit of the D-Bus specification.
const LARGEST: usize = 128 * 1024 * 1024;
/// Far above every real header, so that reading one stays cheap.
const LARGEST_HEADER: usize = 1024 * 1024;
const PREFIX: usize = 16;
const NO_REPLY_EXPECTED: u8 = 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Call,
    /// A result or an error.
    Reply,
    Signal,
    Unknown,
}

pub(crate) struct Message {
    bytes: Zeroizing<Vec<u8>>,
    fds: Vec<OwnedFd>,
    body: usize,
    endian: Endian,
    pub(crate) kind: Kind,
    pub(crate) expects_reply: bool,
    pub(crate) error_name: Option<String>,
    pub(crate) serial: u32,
    pub(crate) reply_serial: Option<u32>,
    pub(crate) path: Option<String>,
    pub(crate) interface: Option<String>,
    pub(crate) member: Option<String>,
    pub(crate) destination: Option<String>,
    pub(crate) sender: Option<String>,
    /// As zbus writes it: several arguments are in brackets, one is not.
    pub(crate) signature: String,
}

type Header<'a> = (u8, u8, u8, u8, u32, u32, Vec<(u8, Variant<'a>)>);

impl Message {
    pub(crate) fn read(from: &mut Incoming) -> io::Result<Self> {
        let mut bytes = Zeroizing::new(Vec::new());
        from.read(PREFIX, &mut bytes)?;
        let endian = match bytes[0] {
            b'l' => Endian::Little,
            b'B' => Endian::Big,
            _ => return Err(malformed()),
        };
        let header = PREFIX + number(&bytes, 12, endian).next_multiple_of(8);
        let length = header + number(&bytes, 4, endian);
        if header > LARGEST_HEADER || length > LARGEST {
            return Err(malformed());
        }
        bytes.reserve_exact(length.min(LARGEST_HEADER) - PREFIX);
        from.read(length - PREFIX, &mut bytes)?;
        let (mut message, fds) = Self::parse(bytes, header, endian).ok_or_else(malformed)?;
        message.fds = from.take_fds(fds)?;
        Ok(message)
    }

    /// A message without its file descriptors, and their number.
    fn parse(bytes: Zeroizing<Vec<u8>>, body: usize, endian: Endian) -> Option<(Self, usize)> {
        let data = Data::new(&bytes[..body], Context::new(endian, 0));
        let ((_, kind, flags, _, _, serial, fields), _) = data.deserialize::<Header<'_>>().ok()?;
        let mut message = Self {
            bytes: Zeroizing::default(),
            fds: Vec::new(),
            body,
            endian,
            kind: match kind {
                1 => Kind::Call,
                2 | 3 => Kind::Reply,
                4 => Kind::Signal,
                _ => Kind::Unknown,
            },
            expects_reply: kind == 1 && flags & NO_REPLY_EXPECTED == 0,
            error_name: None,
            serial,
            reply_serial: None,
            path: None,
            interface: None,
            member: None,
            destination: None,
            sender: None,
            signature: String::new(),
        };
        let mut fds = 0;
        let mut seen = [false; 10];
        for (code, value) in fields {
            // The bus refuses a field that is there twice, so what it reads is what is read here.
            if let Some(seen) = seen.get_mut(usize::from(code))
                && std::mem::replace(seen, true)
            {
                return None;
            }
            let text = match (code, value) {
                (1, Variant::ObjectPath(path)) => {
                    message.path = Some(path.to_string());
                    continue;
                }
                (5, Variant::U32(serial)) => {
                    message.reply_serial = Some(serial);
                    continue;
                }
                (8, Variant::Signature(Signature::Unit)) => continue,
                (8, Variant::Signature(signature)) => {
                    message.signature = signature.to_string();
                    continue;
                }
                (9, Variant::U32(count)) => {
                    fds = usize::try_from(count).ok()?;
                    continue;
                }
                (2 | 3 | 4 | 6 | 7, Variant::Str(text)) => text.to_string(),
                (0..=9, _) => return None,
                _ => continue,
            };
            match code {
                2 => message.interface = Some(text),
                3 => message.member = Some(text),
                4 if kind == 3 => message.error_name = Some(text),
                6 => message.destination = Some(text),
                7 => message.sender = Some(text),
                _ => {}
            }
        }
        // The bus lets no error without a name pass.
        if kind == 3 && message.error_name.is_none() {
            return None;
        }
        message.bytes = bytes;
        Some((message, fds))
    }

    pub(crate) fn send(&self, to: &Outgoing) -> io::Result<()> {
        to.send(&self.bytes, &self.fds)
    }

    pub(crate) fn length(&self) -> usize {
        self.bytes.len()
    }

    pub(crate) fn has_fds(&self) -> bool {
        !self.fds.is_empty()
    }

    pub(crate) fn body(&self) -> &[u8] {
        &self.bytes[self.body..]
    }

    /// How the body is written. A body always starts at a multiple of 8.
    pub(crate) fn context(&self) -> Context {
        Context::new(self.endian, 0)
    }

    /// The number at a place in the body.
    pub(crate) fn number(&self, at: usize) -> Option<usize> {
        (self.body().len() >= at + 4).then(|| number(self.body(), at, self.endian))
    }

    /// The same message with another start of its body. What follows the first `replaced` bytes
    /// stays, and the whole has the same type as before.
    pub(crate) fn with_start(mut self, start: &[u8], replaced: usize) -> io::Result<Self> {
        let rest = &self.body()[replaced..];
        let length = start.len() + rest.len();
        if self.body + length > LARGEST {
            return Err(malformed());
        }
        let mut bytes = Zeroizing::new(Vec::with_capacity(self.body + length));
        bytes.extend_from_slice(&self.bytes[..self.body]);
        bytes.extend_from_slice(start);
        bytes.extend_from_slice(rest);
        let length = u32::try_from(length).map_err(|_| malformed())?;
        bytes[4..8].copy_from_slice(&match self.endian {
            Endian::Little => length.to_le_bytes(),
            Endian::Big => length.to_be_bytes(),
        });
        self.bytes = bytes;
        Ok(self)
    }
}

/// An error that answers a call, as the bus itself would send it.
pub(crate) fn error(reply_to: u32, name: &str, text: &str) -> zbus::Result<zbus::Message> {
    let serial = NonZeroU32::new(reply_to).ok_or(zbus::Error::InvalidField)?;
    zbus::Message::error_for_serial(CLIENT, serial, name)
        .sender("org.freedesktop.DBus")
        .build(&text)
}

/// Nobody reads the destination of a message that arrived.
const CLIENT: &str = ":1.0";

fn number(bytes: &[u8], at: usize, endian: Endian) -> usize {
    let number = [bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]];
    let number = match endian {
        Endian::Little => u32::from_le_bytes(number),
        Endian::Big => u32::from_be_bytes(number),
    };
    number as usize
}

fn malformed() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
