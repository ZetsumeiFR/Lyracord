mod artifact;
mod pinned;
pub(crate) use artifact::TrustedArtifact;
#[cfg(target_os = "macos")]
mod identity;
mod platform;
use crate::{SandboxError, wire};
pub(crate) use pinned::Program;
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
};
use std::{
    io::{self, Read, Write},
    os::{
        fd::OwnedFd,
        unix::{net::UnixStream, process::ExitStatusExt},
    },
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};
#[cfg(test)]
use wasmtime::{Engine, Precompiled};

struct Guard {
    child: Child,
    reaped: bool,
}
impl Drop for Guard {
    fn drop(&mut self) {
        if !self.reaped {
            drop(self.child.kill());
            drop(self.child.wait());
        }
    }
}

fn status(s: ExitStatus) -> Result<(), SandboxError> {
    if s.success() {
        return Ok(());
    }
    // Only these are certainly the file's own fault. A kill can come from anywhere, and an
    // abort follows from any failed allocation.
    Err(match (s.code(), s.signal()) {
        (Some(wire::RESOURCES), _) | (_, Some(libc::SIGXCPU)) => SandboxError::PreparationLimit,
        (Some(wire::INVALID), _) => SandboxError::Component,
        (_, Some(_)) => SandboxError::PreparationInterrupted,
        _ => SandboxError::CompilerUnavailable,
    })
}
fn frame(buf: &[u8]) -> Result<Option<usize>, SandboxError> {
    let head = wire::BUILD.as_bytes();
    let common = buf.len().min(head.len());
    if buf[..common] != head[..common] {
        return Err(SandboxError::HelperProtocol);
    }
    let Some(length) = buf.get(head.len()..head.len() + 4) else {
        return Ok(None);
    };
    let n = u32::from_be_bytes(
        length
            .try_into()
            .map_err(|_| SandboxError::HelperProtocol)?,
    ) as usize;
    if n == 0 || n > wire::ARTIFACT_LIMIT || buf.len() > head.len() + 4 + n {
        return Err(SandboxError::HelperProtocol);
    }
    Ok(Some(n))
}

struct Launch {
    cmd: Command,
    unconfirmed: Option<platform::Unconfirmed>,
}
impl From<Command> for Launch {
    fn from(cmd: Command) -> Self {
        Self {
            cmd,
            unconfirmed: None,
        }
    }
}

fn exchange(
    mut launch: Launch,
    bytes: &[u8],
    wall: Duration,
    started: impl FnOnce(u32),
) -> Result<Vec<u8>, SandboxError> {
    let end = Instant::now() + wall;
    let cmd = &mut launch.cmd;
    // UnixStream::write suppresses SIGPIPE without changing the enclosing
    // client's signal handlers if a helper dies before consuming its input.
    let (mut input, reader) = UnixStream::pair().map_err(|_| SandboxError::CompilerUnavailable)?;
    input
        .set_nonblocking(true)
        .map_err(|_| SandboxError::CompilerUnavailable)?;
    cmd.env_clear()
        .current_dir("/")
        .stdin(Stdio::from(OwnedFd::from(reader)))
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    platform::configure(cmd);
    let mut guard = Guard {
        child: cmd.spawn().map_err(|_| SandboxError::HelperUnavailable)?,
        reaped: false,
    };
    let mut unconfirmed = launch.unconfirmed;
    started(guard.child.id());
    let mut output = guard
        .child
        .stdout
        .take()
        .ok_or(SandboxError::HelperProtocol)?;
    for fd in [
        std::os::fd::AsFd::as_fd(&input),
        std::os::fd::AsFd::as_fd(&output),
    ] {
        let flags = fcntl_getfl(fd).map_err(|_| SandboxError::CompilerUnavailable)?;
        fcntl_setfl(fd, flags | OFlags::NONBLOCK).map_err(|_| SandboxError::CompilerUnavailable)?;
    }
    let mut request = (bytes.len() as u32).to_be_bytes().to_vec();
    request.extend_from_slice(bytes);
    let mut sent = 0;
    let mut response = Vec::new();
    let mut eof = false;
    loop {
        if Instant::now() >= end {
            return Err(SandboxError::PreparationInterrupted);
        }
        if !guard.reaped {
            if let Some(s) = guard
                .child
                .try_wait()
                .map_err(|_| SandboxError::CompilerUnavailable)?
            {
                guard.reaped = true;
                status(s)?;
            } else {
                match platform::over_memory(guard.child.id()) {
                    // Only on macOS, where the measured footprint is the helper's own.
                    Ok(true) => return Err(SandboxError::PreparationLimit),
                    Ok(false) => {}
                    Err(_) => {
                        // The child may have exited between try_wait and
                        // the footprint query. Fail closed if it is still live.
                        let s = guard
                            .child
                            .try_wait()
                            .map_err(|_| SandboxError::CompilerUnavailable)?
                            .ok_or(SandboxError::CompilerUnavailable)?;
                        guard.reaped = true;
                        status(s)?;
                    }
                }
            }
        }
        let mut progress = false;
        // `frame` has compared the line.
        if response.len() >= wire::BUILD.len()
            && let Some(helper) = unconfirmed.take()
        {
            helper
                .confirm(guard.child.id())
                .map_err(|_| SandboxError::HelperUnavailable)?;
        }
        if unconfirmed.is_none() && sent < request.len() {
            match input.write(&request[sent..]) {
                Ok(n) => {
                    sent += n;
                    progress = n != 0;
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::BrokenPipe
                            | io::ErrorKind::ConnectionReset
                            | io::ErrorKind::NotConnected
                    ) =>
                {
                    sent = request.len()
                }
                Err(_) => return Err(SandboxError::CompilerUnavailable),
            }
        }
        if !eof {
            let mut chunk = [0; 8192];
            let offset = wire::BUILD.len() + 4;
            let ceiling = offset + frame(&response)?.unwrap_or(0);
            let read_len = (ceiling - response.len()).clamp(1, chunk.len());
            match output.read(&mut chunk[..read_len]) {
                Ok(0) => eof = true,
                Ok(n) => {
                    if n > ceiling - response.len() {
                        return Err(SandboxError::HelperProtocol);
                    }
                    response.extend_from_slice(&chunk[..n]);
                    if let Some(size) = frame(&response)?
                        && response.len() == offset
                    {
                        response
                            .try_reserve_exact(size)
                            .map_err(|_| SandboxError::PreparationInterrupted)?;
                    }
                    progress = true;
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) => {}
                Err(_) => return Err(SandboxError::HelperProtocol),
            }
        }
        if guard.reaped && eof {
            let n = frame(&response)?.ok_or(SandboxError::HelperProtocol)?;
            let offset = wire::BUILD.len() + 4;
            if response.len() != offset + n {
                return Err(SandboxError::HelperProtocol);
            }
            response.drain(..offset);
            return Ok(response);
        }
        if !progress {
            let mut fds = Vec::with_capacity(2);
            if !eof {
                fds.push(PollFd::new(&output, PollFlags::IN));
            }
            if unconfirmed.is_none() && sent < request.len() {
                fds.push(PollFd::new(&input, PollFlags::OUT));
            }
            let remaining = end
                .saturating_duration_since(Instant::now())
                .min(Duration::from_millis(5));
            match poll(
                &mut fds,
                Some(&Timespec {
                    tv_sec: 0,
                    tv_nsec: remaining.subsec_nanos().into(),
                }),
            ) {
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(_) => return Err(SandboxError::CompilerUnavailable),
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn stand_in(script: &str, wall: Duration) -> Result<Vec<u8>, SandboxError> {
    let mut cmd = Command::new("/bin/sh");
    cmd.args(["-c", script, "stand-in", wire::BUILD.trim_end()]);
    exchange(cmd.into(), b"", wall, |_| {})
}

#[cfg(test)]
pub(crate) fn test_exchange(script: &str, wall: Duration) -> Result<(), SandboxError> {
    let artifact = stand_in(script, wall)?;
    if Engine::detect_precompiled(&artifact) != Some(Precompiled::Component) {
        return Err(SandboxError::HelperProtocol);
    }
    // Deliberately never deserialize stand-in output.
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
mod darwin_tests;
#[cfg(all(test, target_os = "linux"))]
mod lifetime_tests;
