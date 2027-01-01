//! A private bus with a private keyring in a temporary folder, and a bare client for it. Nothing
//! here reaches the user's own session, bus or keyring, and every record is invented.
#![allow(dead_code)]

pub mod client;

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{BufRead, BufReader, Write},
    ops::ControlFlow,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread::JoinHandle,
    time::Duration,
};

pub use client::Client;
use tempfile::TempDir;
use zbus::{DynamicType, Message, OwnedObjectPath, message::Type};

pub const REGULAR: &str = "com.discord.libdiscord.storage.integrated";
pub const SECRETS: &str = "org.freedesktop.secrets";
pub const SERVICE_PATH: &str = "/org/freedesktop/secrets";
pub const LOGIN: &str = "/org/freedesktop/secrets/collection/login";
pub const SERVICE: &str = "org.freedesktop.Secret.Service";
pub const COLLECTION: &str = "org.freedesktop.Secret.Collection";
pub const ITEM: &str = "org.freedesktop.Secret.Item";
pub const PROPERTIES: &str = "org.freedesktop.DBus.Properties";
const PASSWORD: &str = "an invented password";

/// The longest wait for anything. Only a failure takes that long.
pub const PATIENCE: Duration = Duration::from_secs(60);

pub struct Process(pub Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// A bus without service files, so that it never starts a program of the system.
pub struct Bus {
    pub keyring: Option<Process>,
    daemon: Process,
    /// Every address that it listens at: a path and an abstract name.
    pub addresses: String,
    pub folder: TempDir,
}

impl Bus {
    pub fn start() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("bus");
        let name = path.display();
        let config = folder.path().join("bus.conf");
        fs::write(
            &config,
            format!(
                r#"<busconfig><type>session</type>
                <listen>unix:path={name}</listen><listen>unix:abstract={name}</listen>
                <policy context="default"><allow send_destination="*" eavesdrop="true"/>
                <allow eavesdrop="true"/><allow own="*"/></policy></busconfig>"#
            ),
        )
        .unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg("--nofork")
            .arg("--print-address")
            .arg(format!("--config-file={}", config.display()))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut addresses = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut addresses)
            .unwrap();
        Self {
            keyring: None,
            daemon: Process(daemon),
            addresses: addresses.trim().to_owned(),
            folder,
        }
    }

    pub fn with_keyring() -> Self {
        let mut bus = Self::start();
        let mut watcher = bus.client();
        watcher.watch("type='signal',member='NameOwnerChanged',arg0='org.freedesktop.secrets'");
        let mut keyring = bus
            .command("gnome-keyring-daemon")
            .args(["--foreground", "--unlock", "--components=secrets"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        keyring
            .stdin
            .take()
            .unwrap()
            .write_all(PASSWORD.as_bytes())
            .unwrap();
        bus.keyring = Some(Process(keyring));
        watcher.signal("NameOwnerChanged");
        bus
    }

    pub fn path(&self) -> PathBuf {
        self.folder.path().join("bus")
    }

    pub fn address(&self) -> String {
        format!("unix:path={}", self.path().display())
    }

    pub fn client(&self) -> Client {
        Client::connect(&self.address())
    }

    /// A program that sees only this bus and this folder.
    pub fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.folder.path())
            .env("XDG_RUNTIME_DIR", self.folder.path())
            .env("LANG", "C.UTF-8")
            .env("DBUS_SESSION_BUS_ADDRESS", self.address());
        command
    }

    pub fn proxy_folder(&self) -> PathBuf {
        self.folder.path().join("proxy")
    }
}

pub fn stand_in() -> PathBuf {
    let tests = std::env::current_exe().unwrap();
    let programs = tests
        .ancestors()
        .map(|folder| folder.join("examples/stand-in-client"));
    programs
        .into_iter()
        .find(|program| program.exists())
        .unwrap()
}

/// Runs the stand-in client at an address.
pub fn run(bus: &Bus, address: &str, arguments: &[&str]) -> Output {
    bus.command(stand_in())
        .env("DBUS_SESSION_BUS_ADDRESS", address)
        .args(arguments)
        .output()
        .unwrap()
}

pub fn text(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}

pub fn attributes<'a>(service: &'a str, username: &'a str) -> HashMap<&'a str, &'a str> {
    HashMap::from([
        ("service", service),
        ("target", "default"),
        ("username", username),
    ])
}

pub fn path(text: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(text.to_owned()).unwrap()
}

/// Locks the keyring, or unlocks it without a question, as another program.
pub fn set_locked(bus: &Bus, locked: bool) {
    let mut other = bus.client();
    if locked {
        other.service("Lock", &vec![path(LOGIN)]).unwrap();
        return;
    }
    let password = (other.session(), &b""[..], PASSWORD.as_bytes(), "text/plain");
    let hidden = "org.gnome.keyring.InternalUnsupportedGuiltRiddenInterface";
    let body = (path(LOGIN), password);
    other
        .call(
            SECRETS,
            SERVICE_PATH,
            hidden,
            "UnlockWithMasterPassword",
            &body,
        )
        .unwrap();
}

/// Writes the stand-ins for the records of a regular client, with the names of the real ones.
pub fn write_regular(bus: &Bus) -> BTreeMap<String, (String, Vec<u8>)> {
    let mut keyring = bus.client();
    for username in ["1:token", "multi:1:token", "multi:1:grants"] {
        let secret = format!("regular {username}");
        // gnome-keyring adds this one by itself when it reads its file again.
        let mut attributes = attributes(REGULAR, username);
        attributes.insert("xdg:schema", "org.freedesktop.Secret.Generic");
        keyring
            .create(&attributes, secret.as_bytes(), true)
            .unwrap();
    }
    let records = keyring.records(REGULAR);
    assert_eq!(records.len(), 3);
    records
}

pub fn message<B: serde_body::Body>(
    destination: &str,
    path: &str,
    interface: &str,
    member: &str,
    body: &B,
) -> Message {
    Message::method_call(path, member)
        .destination(destination)
        .interface(interface)
        .build(body)
        .unwrap()
}

/// A program on the bus that answers every call itself, until the bus ends or it says stop. As a secret
/// service it also has the other name of gnome-keyring.
pub fn serve(
    bus: &Bus,
    name: &str,
    answer: impl FnMut(&mut Client, &Message) -> ControlFlow<()> + Send + 'static,
) -> JoinHandle<()> {
    match name {
        SECRETS => serve_names(bus, &["org.gnome.keyring", SECRETS], answer),
        name => serve_names(bus, &[name], answer),
    }
}

/// A secret service of another kind, such as KWallet or KeePassXC.
pub fn serve_other_keyring(
    bus: &Bus,
    answer: impl FnMut(&mut Client, &Message) -> ControlFlow<()> + Send + 'static,
) -> JoinHandle<()> {
    serve_names(bus, &[SECRETS], answer)
}

fn serve_names(
    bus: &Bus,
    names: &[&str],
    mut answer: impl FnMut(&mut Client, &Message) -> ControlFlow<()> + Send + 'static,
) -> JoinHandle<()> {
    let mut service = bus.client();
    for name in names {
        service.bus("RequestName", &(name, 0u32)).unwrap();
    }
    std::thread::spawn(move || {
        loop {
            let message = service.next();
            if message.message_type() == Type::MethodCall
                && answer(&mut service, &message).is_break()
            {
                return;
            }
        }
    })
}

pub fn answer<B: serde_body::Body>(service: &mut Client, call: &Message, body: &B) {
    let reply = Message::method_return(&call.header()).build(body).unwrap();
    service.send(&reply);
}

/// What the bodies of messages need, in one name.
pub mod serde_body {
    pub trait Body: serde::Serialize + super::DynamicType {}
    impl<T: serde::Serialize + super::DynamicType> Body for T {}
}

pub fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
}
