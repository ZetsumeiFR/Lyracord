use crate::{COMPONENT_BYTES, admission, wire};
use rustix::process::{Resource, Rlimit, setrlimit};
use std::io::{self, Read, Write};

fn restrict() -> rustix::io::Result<()> {
    // The dynamic loader has finished. The parent supplies pipes on 0 and
    // 1 and /dev/null on 2. With no spare FD the compiler cannot open a file
    // or create a socket. It never loads or instantiates a guest.
    for (resource, soft, hard) in [
        (Resource::Cpu, wire::CPU, wire::CPU_HARD),
        (Resource::Core, 0, 0),
        (Resource::Nofile, 3, 3),
    ] {
        setrlimit(
            resource,
            Rlimit {
                current: Some(soft),
                maximum: Some(hard),
            },
        )?;
    }
    #[cfg(target_os = "linux")]
    setrlimit(
        Resource::As,
        Rlimit {
            current: Some(wire::MEMORY),
            maximum: Some(wire::MEMORY),
        },
    )?;
    Ok(())
}
fn run() -> Result<(), i32> {
    restrict().map_err(|_| wire::INTERNAL)?;
    #[cfg(target_os = "macos")]
    crate::darwin::guard().map_err(|_| wire::INTERNAL)?;
    // The first line tells the client that this program runs. It waits for that on macOS.
    let mut out = io::stdout();
    out.write_all(wire::BUILD.as_bytes())
        .and_then(|_| out.flush())
        .map_err(|_| wire::INTERNAL)?;
    let mut n = [0; 4];
    let mut input = io::stdin().lock();
    input.read_exact(&mut n).map_err(|_| wire::INTERNAL)?;
    let n = u32::from_be_bytes(n) as usize;
    if n == 0 {
        return out
            .write_all(&5u32.to_be_bytes())
            .and_then(|_| out.write_all(b"READY"))
            .and_then(|_| out.flush())
            .map_err(|_| wire::INTERNAL);
    }
    if n > COMPONENT_BYTES {
        return Err(wire::INVALID);
    }
    let mut bytes = vec![0; n];
    input.read_exact(&mut bytes).map_err(|_| wire::INTERNAL)?;
    drop(input);
    // The parent keeps stdin open after the framed request. EOF (parent
    // death included) terminates native compilation even on Darwin.
    std::thread::Builder::new()
        .name("parent-lifetime".into())
        .spawn(|| {
            let mut b = [0];
            while let Err(e) = io::stdin().lock().read(&mut b) {
                if e.kind() != io::ErrorKind::Interrupted {
                    break;
                }
            }
            std::process::exit(wire::INTERNAL)
        })
        .map_err(|_| wire::INTERNAL)?;
    admission::check(&bytes).map_err(|_| wire::INVALID)?;
    let engine = wasmtime::Engine::new(&wire::config().map_err(|_| wire::INTERNAL)?)
        .map_err(|_| wire::INTERNAL)?;
    let artifact = engine.precompile_component(&bytes).map_err(|err| {
        // Past its own limit the helper has already ended, see memory.rs.
        if err.is::<wasmtime::OutOfMemory>() {
            wire::INTERNAL
        } else {
            wire::INVALID
        }
    })?;
    if artifact.is_empty() || artifact.len() > wire::ARTIFACT_LIMIT {
        return Err(wire::RESOURCES);
    }
    out.write_all(&(artifact.len() as u32).to_be_bytes())
        .and_then(|_| out.write_all(&artifact))
        .and_then(|_| out.flush())
        .map_err(|_| wire::INTERNAL)
}
pub fn main() -> i32 {
    run().err().unwrap_or(0)
}

#[test]
fn post_loader_cannot_open_files_or_sockets() {
    const KEY: &str = "LYRACORD_TEST_NOFILE_CHILD";
    if std::env::var_os(KEY).is_some() {
        restrict().unwrap();
        let cpu = rustix::process::getrlimit(Resource::Cpu);
        assert_eq!((cpu.current, cpu.maximum), (Some(10), Some(11)));
        let expected = Some(rustix::io::Errno::MFILE.raw_os_error());
        assert_eq!(
            std::fs::File::open("/dev/null").unwrap_err().raw_os_error(),
            expected
        );
        assert_eq!(
            std::net::UdpSocket::bind("127.0.0.1:0")
                .unwrap_err()
                .raw_os_error(),
            expected
        );
        return;
    }
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "helper_main::post_loader_cannot_open_files_or_sockets",
        ])
        .env_clear()
        .env(KEY, "1")
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stdout)
    );
}
