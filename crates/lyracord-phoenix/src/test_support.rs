//! What several test modules share: packages, and a local HTTP server that misbehaves on demand.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use url::Url;

/// What happens after the first `after` bytes of a body.
#[derive(Clone, Copy)]
pub(crate) enum Fault {
    /// The server closes the connection.
    Cut { after: usize },
    /// The server sends nothing more and waits until the client gives up.
    Stall { after: usize },
}

#[derive(Clone)]
pub(crate) struct Reply {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
    pub fault: Option<Fault>,
}

impl Reply {
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: body.into(),
            fault: None,
        }
    }

    pub fn redirect(location: impl Into<String>) -> Self {
        Self {
            status: 302,
            headers: vec![("Location", location.into())],
            ..Self::ok("")
        }
    }
}

#[derive(Default)]
struct Shared {
    replies: BTreeMap<String, Reply>,
    requests: Vec<String>,
    stopped: bool,
}

pub(crate) struct TestServer {
    pub address: SocketAddr,
    shared: Arc<Mutex<Shared>>,
    thread: Option<JoinHandle<()>>,
}

impl TestServer {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let seen = Arc::clone(&shared);
        let thread = std::thread::spawn(move || {
            for stream in listener.incoming() {
                if seen.lock().unwrap().stopped {
                    return;
                }
                // The client may hang up at any point; that is what several tests are about.
                drop(answer(&stream.unwrap(), &seen));
            }
        });
        Self {
            address,
            shared,
            thread: Some(thread),
        }
    }

    pub fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://{}{path}", self.address)).unwrap()
    }

    /// Answers every request for `path`, without its query, with `reply`.
    pub fn serve(&self, path: &str, reply: Reply) {
        let mut shared = self.shared.lock().unwrap();
        shared.replies.insert(path.to_owned(), reply);
    }

    /// The head of every request so far.
    pub fn requests(&self) -> Vec<String> {
        self.shared.lock().unwrap().requests.clone()
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.shared.lock().unwrap().stopped = true;
        // Wakes the accept loop so that it sees the flag.
        drop(TcpStream::connect(self.address));
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

fn answer(mut stream: &TcpStream, shared: &Mutex<Shared>) -> std::io::Result<()> {
    let mut head = String::new();
    let mut reader = BufReader::new(stream);
    while !head.ends_with("\r\n\r\n") {
        if reader.read_line(&mut head)? == 0 {
            return Ok(());
        }
    }
    let target = head.split(' ').nth(1).unwrap().to_owned();
    let path = target.split('?').next().unwrap();
    let reply = {
        let mut shared = shared.lock().unwrap();
        shared.requests.push(head);
        shared.replies.get(path).cloned()
    };
    let reply = reply.unwrap_or_else(|| Reply {
        status: 404,
        ..Reply::ok("")
    });
    write!(
        stream,
        "HTTP/1.1 {} Test\r\nConnection: close\r\n",
        reply.status
    )?;
    write!(stream, "Content-Length: {}\r\n", reply.body.len())?;
    for (name, value) in &reply.headers {
        write!(stream, "{name}: {value}\r\n")?;
    }
    stream.write_all(b"\r\n")?;
    match reply.fault {
        None => stream.write_all(&reply.body),
        Some(Fault::Cut { after }) => stream.write_all(&reply.body[..after]),
        Some(Fault::Stall { after }) => {
            stream.write_all(&reply.body[..after])?;
            // Returns once the client has closed its side.
            reader.read_to_end(&mut Vec::new()).map(drop)
        }
    }
}

/// Compresses a tar archive the way Discord does.
pub(crate) fn compress(tar: &[u8]) -> Vec<u8> {
    let mut package = Vec::new();
    let options = brotli::enc::BrotliEncoderParams {
        quality: 1,
        ..Default::default()
    };
    brotli::BrotliCompress(&mut &*tar, &mut package, &options).unwrap();
    package
}
