//! The lines that both sides exchange before the first message.
//!
//! They pass through unchanged. The proxy only has to know where the messages start, and both sides
//! have to agree on it: otherwise messages could pass as lines, which nobody checks.

use std::{
    io,
    sync::mpsc::{Receiver, Sender},
};

use zeroize::Zeroizing;

use crate::stream::{Incoming, Outgoing};

const LONGEST_LINE: usize = 16 * 1024;
const COMMANDS: [&[u8]; 6] = [
    b"AUTH",
    b"CANCEL",
    b"DATA",
    b"ERROR",
    b"NEGOTIATE_UNIX_FD",
    b"BEGIN",
];

/// Passes the lines of the client on, up to and with its `BEGIN`. That one waits until the bus
/// accepted the client, because the bus reads messages only then. Each answer of the bus says
/// whether it did.
pub(crate) fn from_client(
    client: &mut Incoming,
    bus: &Outgoing,
    answers: &Receiver<bool>,
) -> io::Result<()> {
    let mut credentials = Zeroizing::new(Vec::new());
    client.read(1, &mut credentials)?;
    if credentials[..] != [0] {
        return Err(io::ErrorKind::InvalidData.into());
    }
    bus.send(&credentials, &[])?;
    let mut questions = 0;
    loop {
        let line = line(client)?;
        let text = &line[..line.len() - 2];
        let command = text.split(|byte| *byte == b' ').next().unwrap_or_default();
        if !COMMANDS.contains(&command) || text.iter().any(u8::is_ascii_control) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if command != b"BEGIN" {
            questions += usize::from(matches!(command, b"AUTH" | b"CANCEL" | b"ERROR"));
            bus.send(&line, &[])?;
            continue;
        }
        if text != b"BEGIN" {
            return Err(io::ErrorKind::InvalidData.into());
        }
        return match (0..questions).any(|_| answers.recv() == Ok(true)) {
            true => bus.send(&line, &[]),
            false => Err(io::ErrorKind::PermissionDenied.into()),
        };
    }
}

/// Passes the lines of the bus on. Its first message starts with the letter of a byte order, and
/// no line does.
pub(crate) fn from_bus(
    bus: &mut Incoming,
    client: &Outgoing,
    answers: &Sender<bool>,
) -> io::Result<()> {
    while !matches!(bus.peek()?, b'l' | b'B') {
        let line = line(bus)?;
        client.send(&line, &[])?;
        let accepted = line.starts_with(b"OK ");
        if accepted || line.starts_with(b"REJECTED") {
            // It fails only when the client is gone.
            let _ = answers.send(accepted);
        }
    }
    Ok(())
}

pub(crate) fn line(from: &mut Incoming) -> io::Result<Zeroizing<Vec<u8>>> {
    let mut line = Zeroizing::new(Vec::new());
    while !line.ends_with(b"\r\n") {
        if line.len() == LONGEST_LINE {
            return Err(io::ErrorKind::InvalidData.into());
        }
        from.read(1, &mut line)?;
    }
    Ok(line)
}
