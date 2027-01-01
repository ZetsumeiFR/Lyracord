//! Bytes and file descriptors of a socket.

use std::{
    collections::VecDeque,
    io::{self, IoSlice, IoSliceMut},
    mem::MaybeUninit,
    os::{
        fd::{AsFd, BorrowedFd, OwnedFd},
        unix::net::UnixStream,
    },
    sync::{Mutex, PoisonError},
};

use rustix::{
    io::Errno,
    net::{
        RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
        SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
    },
};
use zeroize::{Zeroize, Zeroizing};

/// The most file descriptors that Linux passes at once.
const MAX_FDS: usize = 253;
const BUFFER: usize = 8 * 1024;
/// Memory grows in steps as the bytes arrive, so a length alone reserves none.
const STEP: usize = 1024 * 1024;

pub(crate) struct Incoming {
    stream: UnixStream,
    buffer: Zeroizing<[u8; BUFFER]>,
    start: usize,
    end: usize,
    fds: VecDeque<OwnedFd>,
}

impl Incoming {
    pub(crate) fn new(stream: UnixStream) -> Self {
        let buffer = Zeroizing::new([0; BUFFER]);
        Self {
            stream,
            buffer,
            start: 0,
            end: 0,
            fds: VecDeque::new(),
        }
    }

    /// The next byte, which stays.
    pub(crate) fn peek(&mut self) -> io::Result<u8> {
        if self.start == self.end {
            self.end = receive(&self.stream, &mut self.buffer[..], &mut self.fds)?;
            self.start = 0;
        }
        Ok(self.buffer[self.start])
    }

    /// Appends the next bytes.
    pub(crate) fn read(&mut self, length: usize, into: &mut Zeroizing<Vec<u8>>) -> io::Result<()> {
        let mut filled = into.len();
        let whole = filled + length;
        while filled < whole {
            let missing = whole - filled;
            if into.len() == filled {
                into.resize(filled + missing.min(STEP), 0);
            }
            // Only a long rest goes straight to its place. What comes after it stays in the buffer.
            if self.start == self.end && missing >= BUFFER {
                filled += receive(&self.stream, &mut into[filled..], &mut self.fds)?;
                continue;
            }
            self.peek()?;
            let count = (into.len() - filled).min(self.end - self.start);
            let taken = self.start..self.start + count;
            into[filled..filled + count].copy_from_slice(&self.buffer[taken.clone()]);
            self.buffer[taken].zeroize();
            self.start += count;
            filled += count;
        }
        Ok(())
    }

    /// The file descriptors of a message. They come with its first bytes at the latest.
    pub(crate) fn take_fds(&mut self, count: usize) -> io::Result<Vec<OwnedFd>> {
        if count > self.fds.len() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(self.fds.drain(..count).collect())
    }
}

fn receive(stream: &UnixStream, into: &mut [u8], fds: &mut VecDeque<OwnedFd>) -> io::Result<usize> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
    loop {
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let mut data = [IoSliceMut::new(into)];
        let received = match recvmsg(stream, &mut data, &mut control, RecvFlags::CMSG_CLOEXEC) {
            Err(Errno::INTR) => continue,
            received => received?,
        };
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(arrived) = message {
                fds.extend(arrived);
            }
        }
        // No bus lets a message have more, and what waits here belongs to one that is still coming.
        if received.flags.contains(ReturnFlags::CTRUNC) || fds.len() > 2 * MAX_FDS {
            return Err(io::ErrorKind::InvalidData.into());
        }
        return match received.bytes {
            0 => Err(io::ErrorKind::UnexpectedEof.into()),
            bytes => Ok(bytes),
        };
    }
}

/// The sending side, which several threads use. Each call sends its bytes in one piece.
pub(crate) struct Outgoing(Mutex<UnixStream>);

impl Outgoing {
    pub(crate) fn new(stream: UnixStream) -> Self {
        Self(Mutex::new(stream))
    }

    pub(crate) fn send(&self, bytes: &[u8], fds: &[OwnedFd]) -> io::Result<()> {
        let stream = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let fds: Vec<BorrowedFd<'_>> = fds.iter().map(AsFd::as_fd).collect();
        // The file descriptors go with the first bytes, and only with them.
        let mut sent = send(&stream, bytes, &fds)?;
        while sent < bytes.len() {
            sent += send(&stream, &bytes[sent..], &[])?;
        }
        Ok(())
    }
}

/// Sends some of the bytes, and all of the file descriptors.
fn send(stream: &UnixStream, bytes: &[u8], fds: &[BorrowedFd<'_>]) -> io::Result<usize> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
    loop {
        let mut control = SendAncillaryBuffer::new(&mut space);
        if !fds.is_empty() && !control.push(SendAncillaryMessage::ScmRights(fds)) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        match sendmsg(
            stream,
            &[IoSlice::new(bytes)],
            &mut control,
            SendFlags::NOSIGNAL,
        ) {
            Err(Errno::INTR) => {}
            sent => return Ok(sent?),
        }
    }
}
