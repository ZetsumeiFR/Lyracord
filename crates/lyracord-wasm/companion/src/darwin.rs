use std::{io, time::Duration};

/// Check Darwin's inherited descriptors after exec and before reading input.
/// The hard NOFILE limit is already three, so no further slot can be opened.
#[allow(unsafe_code)]
pub(crate) fn guard() -> io::Result<()> {
    let mut list = [std::mem::MaybeUninit::<libc::proc_fdinfo>::uninit(); 4];
    // SAFETY: proc_pidinfo writes at most the supplied byte count, using
    // proc_fdinfo records for PROC_PIDLISTFDS. We inspect only the count.
    let bytes = unsafe {
        libc::proc_pidinfo(
            std::process::id() as i32,
            libc::PROC_PIDLISTFDS,
            0,
            list.as_mut_ptr().cast(),
            std::mem::size_of_val(&list) as i32,
        )
    };
    if bytes != 3 * std::mem::size_of::<libc::proc_fdinfo>() as i32 {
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
