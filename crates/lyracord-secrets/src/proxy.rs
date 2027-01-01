//! The socket that the client gets instead of the session bus.

use std::{
    collections::HashMap,
    fs, io,
    net::Shutdown,
    os::unix::{
        fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt},
        net::{SocketAddr, UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    process,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use rustix::process::Uid;

use crate::{
    address,
    ends::Ends,
    keyring::{Found, Guard},
    relay,
};

/// Far more than a client uses. Each needs up to nine of the 1024 files that a process may open.
const MOST_CONNECTIONS: usize = 100;
const SOCKET: &str = "bus-";
const PREPARED: &str = "new-";

/// Stands between a client and the session bus while it exists. Dropped, it closes every connection
/// and removes its socket.
pub struct Proxy {
    address: String,
    path: PathBuf,
    listener: UnixListener,
    shared: Arc<Shared>,
    accepting: Option<JoinHandle<()>>,
}

/// Why the client cannot be given a proxy. It must not get the bus itself then.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The address names no socket, or no socket that answers.
    #[error("the session bus cannot be reached")]
    Bus(#[source] io::Error),
    /// Others could open the socket there.
    #[error("{0} is not a private folder of this user")]
    Folder(PathBuf),
    #[error("the socket for the client cannot be made")]
    Socket(#[from] io::Error),
}

/// What keeps the passwords of a desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keyring {
    /// gnome-keyring, with which the proxy is proven.
    Gnome,
    /// Another one, which a client behind the proxy cannot reach.
    Other,
    /// None, and the bus cannot start one.
    Missing,
}

/// Finds out which keyring answers at a bus address in the form of `DBUS_SESSION_BUS_ADDRESS`. The bus
/// starts it if it can, as it would for the client.
pub fn keyring(bus: &str) -> Result<Keyring, StartError> {
    let buses = address::parse(bus);
    address::connect(&buses).map_err(StartError::Bus)?;
    let found = Guard::new(&buses, &Ends::new()).keyring();
    match found.map_err(|_| StartError::Bus(io::ErrorKind::TimedOut.into()))? {
        Found::Gnome(_) => Ok(Keyring::Gnome),
        Found::Other => Ok(Keyring::Other),
        Found::Missing(_) => Ok(Keyring::Missing),
    }
}

#[derive(Default)]
struct Shared {
    stopping: AtomicBool,
    connections: Mutex<HashMap<u64, Arc<Ends>>>,
}

impl Shared {
    fn connections(&self) -> MutexGuard<'_, HashMap<u64, Arc<Ends>>> {
        self.connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Proxy {
    /// Starts a proxy for the bus at an address in the form of `DBUS_SESSION_BUS_ADDRESS`. Its
    /// socket is in the folder, which it makes if needed, and which only the user may open.
    pub fn start(folder: &Path, bus: &str) -> Result<Self, StartError> {
        let buses = address::parse(bus);
        address::connect(&buses).map_err(StartError::Bus)?;
        private_folder(folder)?;
        remove_left(folder)?;
        let (path, listener) = listen(folder)?;
        let address = address::of(&path);
        let shared = Arc::<Shared>::default();
        let mut proxy = Self {
            address,
            path,
            listener,
            shared,
            accepting: None,
        };
        let (listener, shared) = (proxy.listener.try_clone()?, Arc::clone(&proxy.shared));
        let user = rustix::process::geteuid();
        let accepting = thread::Builder::new().name("lyracord-bus".into());
        proxy.accepting =
            Some(accepting.spawn(move || accept(&listener, &buses.into(), &shared, user))?);
        Ok(proxy)
    }

    /// The address for the client, as the value of `DBUS_SESSION_BUS_ADDRESS`.
    pub fn address(&self) -> &str {
        &self.address
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        // Someone who removed it already did no harm.
        let _ = fs::remove_file(&self.path);
        self.shared.stopping.store(true, Ordering::SeqCst);
        // On Linux this wakes the thread that accepts connections.
        let _ = rustix::net::shutdown(&self.listener, rustix::net::Shutdown::Both);
        if let Some(accepting) = self.accepting.take() {
            let _ = accepting.join();
        }
        for ends in self.shared.connections().values() {
            ends.close();
        }
    }
}

fn private_folder(folder: &Path) -> Result<(), StartError> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let data = fs::symlink_metadata(folder)?;
    let user = rustix::process::geteuid().as_raw();
    if data.is_dir() && data.uid() == user && data.mode() & 0o077 == 0 {
        Ok(())
    } else {
        Err(StartError::Folder(folder.to_owned()))
    }
}

/// Removes the sockets of proxies that were killed: nobody listens there.
fn remove_left(folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let is_ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(SOCKET));
        if is_ours
            && entry.file_type()?.is_socket()
            && let Err(error) = UnixStream::connect(entry.path())
            && error.kind() == io::ErrorKind::ConnectionRefused
        {
            match fs::remove_file(entry.path()) {
                // Another proxy that starts now removed it first.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                removed => removed?,
            }
        }
    }
    Ok(())
}

/// A socket gets its name when it listens, so that no other proxy takes it for a left one.
fn listen(folder: &Path) -> io::Result<(PathBuf, UnixListener)> {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    let name = format!(
        "{}-{}",
        process::id(),
        NUMBER.fetch_add(1, Ordering::Relaxed)
    );
    let prepared = folder.join(format!("{PREPARED}{name}"));
    let path = folder.join(format!("{SOCKET}{name}"));
    let listener = UnixListener::bind(&prepared)?;
    let named = fs::set_permissions(&prepared, fs::Permissions::from_mode(0o600))
        .and_then(|()| fs::rename(&prepared, &path));
    if let Err(error) = named {
        fs::remove_file(&prepared)?;
        return Err(error);
    }
    Ok((path, listener))
}

/// Passes the connections of one user on.
fn accept(listener: &UnixListener, buses: &Arc<[SocketAddr]>, shared: &Arc<Shared>, user: Uid) {
    for number in 0.. {
        let client = listener.accept();
        if shared.stopping.load(Ordering::SeqCst) {
            return;
        }
        let Ok((client, _)) = client else {
            // Too many open files, for instance. It passes when a connection ends.
            thread::sleep(Duration::from_millis(100));
            continue;
        };
        let is_user =
            rustix::net::sockopt::socket_peercred(&client).is_ok_and(|peer| peer.uid == user);
        if !is_user || shared.connections().len() >= MOST_CONNECTIONS {
            let _ = client.shutdown(Shutdown::Both);
            continue;
        }
        let ends = Arc::new(Ends::new());
        shared.connections().insert(number, Arc::clone(&ends));
        let (buses, of_thread) = (Arc::clone(buses), Arc::clone(shared));
        let started = thread::Builder::new()
            .name("lyracord-bus".into())
            .spawn(move || {
                // The client sees the end of its connection, and nothing else can be told.
                let _ = relay::run(client, &buses, &ends);
                ends.close();
                of_thread.connections().remove(&number);
            });
        if started.is_err() {
            shared.connections().remove(&number);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;

    use super::*;

    #[test]
    fn a_connection_of_another_user_is_closed_and_never_reaches_the_bus() {
        let folder = tempfile::tempdir().unwrap();
        let bus_path = folder.path().join("bus");
        let bus = UnixListener::bind(&bus_path).unwrap();
        bus.set_nonblocking(true).unwrap();
        let (path, listener) = listen(folder.path()).unwrap();
        let buses = [SocketAddr::from_pathname(&bus_path).unwrap()].into();
        let shared = Arc::<Shared>::default();
        let other = Uid::from_raw(rustix::process::geteuid().as_raw() + 1);
        thread::scope(|scope| {
            scope.spawn(|| accept(&listener, &buses, &shared, other));
            let mut client = UnixStream::connect(&path).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(20)))
                .unwrap();
            let end = client.read(&mut [0]);
            shared.stopping.store(true, Ordering::SeqCst);
            rustix::net::shutdown(&listener, rustix::net::Shutdown::Both).unwrap();
            assert_eq!(end.unwrap(), 0);
        });
        assert_eq!(bus.accept().unwrap_err().kind(), io::ErrorKind::WouldBlock);
    }
}
