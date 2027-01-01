use std::{io, time::Duration};

/// The open descriptors, at most 256 of them.
#[allow(unsafe_code)]
fn descriptors() -> io::Result<Vec<i32>> {
    let empty = libc::proc_fdinfo {
        proc_fd: 0,
        proc_fdtype: 0,
    };
    let mut list = [empty; 256];
    // SAFETY: proc_pidinfo writes at most the supplied byte count, using
    // proc_fdinfo records for PROC_PIDLISTFDS.
    let bytes = unsafe {
        libc::proc_pidinfo(
            std::process::id() as i32,
            libc::PROC_PIDLISTFDS,
            0,
            list.as_mut_ptr().cast(),
            std::mem::size_of_val(&list) as i32,
        )
    };
    let count = usize::try_from(bytes).map_err(|_| io::Error::last_os_error())?
        / std::mem::size_of::<libc::proc_fdinfo>();
    Ok(list[..count].iter().map(|one| one.proc_fd).collect())
}

/// Leaves exactly the three standard descriptors, before any input is read. The client has
/// marked everything else to be closed, but the system libraries of a just started program
/// sometimes hold a socket of their own. The hard NOFILE limit is already three, so nothing
/// can take the place of what is closed here.
#[allow(unsafe_code)]
pub(crate) fn guard() -> io::Result<()> {
    for fd in descriptors()?.into_iter().filter(|fd| *fd > 2) {
        // SAFETY: no code of this program owns a descriptor above two.
        unsafe { libc::close(fd) };
    }
    let mut left = descriptors()?;
    left.sort_unstable();
    if left != [0, 1, 2] {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let parent = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .and_then(rustix::process::Pid::from_raw)
        .ok_or(io::ErrorKind::InvalidInput)?;
    if rustix::process::getppid() != Some(parent) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    std::thread::Builder::new()
        .name("parent-exit".into())
        .spawn(move || {
            while rustix::process::getppid() == Some(parent) {
                std::thread::park_timeout(Duration::from_millis(20));
            }
            std::process::exit(crate::wire::INTERNAL)
        })?;
    Ok(())
}
