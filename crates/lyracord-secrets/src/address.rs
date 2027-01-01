//! Where the session bus listens.

use std::{
    ffi::OsStr,
    io,
    os::{
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStrExt,
            net::{SocketAddr, UnixStream},
        },
    },
    path::Path,
};

use zbus::address::{Address, Transport, transport::Unix, transport::UnixSocket};

/// The sockets of a bus address, which can name several. Only sockets of this computer count.
pub(crate) fn parse(address: &str) -> Vec<SocketAddr> {
    address
        .split(';')
        .filter_map(
            |address| match address.parse::<Address>().ok()?.transport() {
                Transport::Unix(unix) => match unix.path() {
                    UnixSocket::File(path) => SocketAddr::from_pathname(path).ok(),
                    UnixSocket::Abstract(name) => {
                        SocketAddr::from_abstract_name(name.as_bytes()).ok()
                    }
                    _ => None,
                },
                _ => None,
            },
        )
        .collect()
}

/// The address of the session bus: the value of `DBUS_SESSION_BUS_ADDRESS`, or else the usual socket in the
/// user's runtime folder.
pub fn session_bus(variable: Option<&OsStr>, runtime: Option<&Path>) -> Option<String> {
    match variable {
        Some(address) => address.to_str().map(str::to_owned),
        None => runtime.map(|folder| of(&folder.join("bus"))),
    }
}

/// The address of a socket file.
pub(crate) fn of(path: &Path) -> String {
    Address::from(Transport::Unix(Unix::new(UnixSocket::File(path.into())))).to_string()
}

/// Connects to the first socket that answers.
pub(crate) fn connect(sockets: &[SocketAddr]) -> io::Result<UnixStream> {
    let mut last = io::ErrorKind::AddrNotAvailable.into();
    for socket in sockets {
        match UnixStream::connect_addr(socket) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = error,
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_addresses_keep_their_order_and_unknown_ones_are_left_out() {
        let sockets = parse(
            "tcp:host=localhost,port=1;unix:path=/run/a%20b,guid=0123456789abcdef0123456789abcdef;\
             nonsense;unix:abstract=name",
        );
        assert_eq!(sockets.len(), 2);
        assert_eq!(sockets[0].as_pathname(), Some(Path::new("/run/a b")));
        assert_eq!(sockets[1].as_abstract_name(), Some(&b"name"[..]));
        assert_eq!(
            parse(&of(Path::new("/run/a b;,=")))[0]
                .as_pathname()
                .unwrap(),
            "/run/a b;,="
        );
    }
}
