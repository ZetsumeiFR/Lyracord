//! The sockets that have to close together.

use std::{
    io,
    net::Shutdown,
    os::unix::net::UnixStream,
    sync::{Mutex, PoisonError},
};

/// The sockets of one connection. Closing them wakes every thread that waits for one of them.
pub(crate) struct Ends(Mutex<Option<Vec<UnixStream>>>);

impl Ends {
    pub(crate) fn new() -> Self {
        Self(Mutex::new(Some(Vec::new())))
    }

    /// Adds a socket, or fails when they are closed already.
    pub(crate) fn add(&self, stream: &UnixStream) -> io::Result<()> {
        let mut ends = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let streams = ends.as_mut().ok_or(io::ErrorKind::ConnectionAborted)?;
        streams.push(stream.try_clone()?);
        Ok(())
    }

    pub(crate) fn close(&self) {
        let streams = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        for stream in streams.into_iter().flatten() {
            // It fails only when the other side closed it first.
            let _ = stream.shutdown(Shutdown::Both);
        }
    }
}
