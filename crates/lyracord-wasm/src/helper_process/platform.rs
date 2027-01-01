use crate::wire;
use std::{io, os::unix::process::CommandExt, process::Command};

/// Only async-signal-safe syscalls between fork and exec. In particular,
/// this closes no descriptor that Command might still need to report errors.
#[allow(unsafe_code)]
pub(super) fn configure(cmd: &mut Command) {
    #[cfg(target_os = "linux")]
    let parent = rustix::process::getpid();
    #[cfg(target_os = "macos")]
    let maxfd = rustix::process::getrlimit(rustix::process::Resource::Nofile)
        .current
        .unwrap_or(65536)
        .min(65536) as i32;
    // SAFETY: this closure holds only copied integers. No locks, allocator,
    // logging or other code that depends on the state of parent threads.
    unsafe {
        cmd.pre_exec(move || {
            use rustix::process::{Resource, Rlimit, setrlimit};
            // A signal that the client ignores would stay ignored, and an overrun would end
            // by the hard limit's SIGKILL.
            if libc::signal(libc::SIGXCPU, libc::SIG_DFL) == libc::SIG_ERR {
                return Err(io::Error::last_os_error());
            }
            setrlimit(
                Resource::Cpu,
                Rlimit {
                    current: Some(wire::CPU),
                    maximum: Some(wire::CPU_HARD),
                },
            )?;
            setrlimit(
                Resource::Core,
                Rlimit {
                    current: Some(0),
                    maximum: Some(0),
                },
            )?;
            #[cfg(target_os = "linux")]
            {
                setrlimit(
                    Resource::As,
                    Rlimit {
                        current: Some(wire::MEMORY),
                        maximum: Some(wire::MEMORY),
                    },
                )?;
                rustix::process::set_parent_process_death_signal(Some(
                    rustix::process::Signal::KILL,
                ))?;
                if rustix::process::getppid() != Some(parent) {
                    return Err(io::ErrorKind::Interrupted.into());
                }
                if libc::syscall(
                    libc::SYS_close_range,
                    3u32,
                    u32::MAX,
                    libc::CLOSE_RANGE_CLOEXEC,
                ) < 0
                {
                    return Err(io::Error::last_os_error());
                }
            }
            #[cfg(target_os = "macos")]
            for fd in 3..maxfd {
                if libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) < 0
                    && io::Error::last_os_error().raw_os_error() != Some(libc::EBADF)
                {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
}

#[cfg(target_os = "linux")]
pub(super) fn over_memory(_: u32) -> io::Result<bool> {
    Ok(false)
} // RLIMIT_AS in kernel

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(super) fn over_memory(pid: u32) -> io::Result<bool> {
    let mut usage = std::mem::MaybeUninit::<libc::rusage_info_v0>::uninit();
    // SAFETY: Darwin fills exactly rusage_info_v0 for the V0 flavor. The
    // uninitialized buffer is read only after the syscall reports success.
    unsafe {
        if libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V0, usage.as_mut_ptr().cast()) != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(usage.assume_init().ri_phys_footprint > wire::MEMORY)
    }
}

/// A started helper that has not yet shown that it is the pinned one. On Linux the sealed file
/// descriptor leaves no doubt.
#[cfg(target_os = "linux")]
pub(super) enum Unconfirmed {}

#[cfg(target_os = "linux")]
impl Unconfirmed {
    pub(super) fn confirm(self, _pid: u32) -> io::Result<()> {
        match self {}
    }
}

/// macOS scans a new program at its path while it starts, and kills it when the file is gone
/// before the verdict. So a private copy stays until the helper has answered.
#[cfg(target_os = "macos")]
pub(super) struct Unconfirmed {
    /// Of the private copy, when there is one.
    pub(super) directory: Option<tempfile::TempDir>,
    pub(super) identity: super::identity::CodeHash,
}

#[cfg(target_os = "macos")]
impl Unconfirmed {
    /// Removes a copy and compares the code that the kernel checks in the running process
    /// with the pinned bytes. Whatever happened to the file, a wrong program gets no input.
    pub(super) fn confirm(self, pid: u32) -> io::Result<()> {
        if let Some(copy) = self.directory {
            copy.close()?;
        }
        if super::identity::of_process(pid)? == self.identity {
            Ok(())
        } else {
            Err(io::ErrorKind::PermissionDenied.into())
        }
    }
}
