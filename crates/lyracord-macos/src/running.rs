//! Starts the copy, and learns how it ends.
//!
//! macOS gives a program the permissions of the one that started it, and asks for new ones in that one's name. A
//! program that macOS itself starts, as the Dock lets it do, answers for itself. So the launcher asks macOS for the
//! start and is not the parent of the client. The kernel tells it how the client ended all the same.

#![allow(unsafe_code)]

use std::ffi::{OsString, c_int, c_void};
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::mpsc::channel;
use std::time::Duration;

use block2::RcBlock;
use lyracord_guard::BACKGROUND;
use objc2_app_kit::{NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_foundation::{NSArray, NSError, NSString, NSURL};

/// How long macOS may take until the client has started. The first start of a new copy is looked through by macOS.
const PATIENCE: Duration = Duration::from_secs(60);

fn text(text: &std::ffi::OsStr) -> io::Result<objc2::rc::Retained<NSString>> {
    text.to_str()
        .map(NSString::from_str)
        .ok_or_else(|| ErrorKind::InvalidInput.into())
}

/// Starts another instance of the application and returns its process id. It gets the environment of this process.
///
/// # Errors
/// When macOS does not start it, or it ended before macOS knew it.
pub fn open(app: &Path, arguments: &[OsString]) -> io::Result<u32> {
    let url = NSURL::fileURLWithPath(&*text(app.as_os_str())?);
    let arguments = arguments.iter().map(|argument| text(argument));
    let arguments = NSArray::from_retained_slice(&arguments.collect::<io::Result<Vec<_>>>()?);
    let configuration = NSWorkspaceOpenConfiguration::configuration();
    configuration.setArguments(&arguments);
    // A client that runs already takes what the second one hands over, as on Linux.
    configuration.setCreatesNewApplicationInstance(true);
    configuration.setAddsToRecentItems(false);
    // A start from a test must not take the keyboard away.
    configuration.setActivates(std::env::var_os(BACKGROUND).is_none());

    let (answer, answered) = channel();
    let completed = RcBlock::new(
        move |client: *mut NSRunningApplication, error: *mut NSError| {
            // SAFETY: macOS gives valid objects or nothing.
            let (client, error) = unsafe { (client.as_ref(), error.as_ref()) };
            let started = match (client, error) {
                (Some(client), _) => Ok(client.processIdentifier()),
                (None, Some(error)) => Err(error.localizedDescription().to_string()),
                (None, None) => Err("macOS does not say why".to_owned()),
            };
            // Nobody waits any more after a long time.
            let _ = answer.send(started);
        },
    );
    NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
        &url,
        &configuration,
        Some(&completed),
    );
    match answered.recv_timeout(PATIENCE) {
        Ok(Ok(pid)) => u32::try_from(pid)
            .ok()
            .filter(|pid| *pid > 0)
            .ok_or_else(|| io::Error::other("it ended at once")),
        Ok(Err(reason)) => Err(io::Error::other(reason)),
        Err(_) => Err(ErrorKind::TimedOut.into()),
    }
}

/// Waits for the end of a process that need not be a child of this one.
#[derive(Debug)]
pub struct Watch(OwnedFd);

impl Watch {
    /// # Errors
    /// When there is no such process, or it belongs to another user.
    pub fn new(pid: u32) -> io::Result<Self> {
        // SAFETY: gives a new descriptor or an error.
        let queue = unsafe {
            let queue = libc::kqueue();
            if queue < 0 {
                return Err(io::Error::last_os_error());
            }
            OwnedFd::from_raw_fd(queue)
        };
        let watch = Self(queue);
        let wanted = libc::kevent {
            ident: usize::try_from(pid).map_err(|_| ErrorKind::InvalidInput)?,
            filter: libc::EVFILT_PROC,
            flags: libc::EV_ADD | libc::EV_ONESHOT,
            fflags: libc::NOTE_EXIT | libc::NOTE_EXITSTATUS,
            data: 0,
            udata: ptr::null_mut(),
        };
        // SAFETY: one change is read, and no event is asked for.
        let failed = unsafe {
            libc::kevent(
                watch.0.as_raw_fd(),
                &raw const wanted,
                1,
                ptr::null_mut(),
                0,
                ptr::null(),
            )
        };
        if failed == 0 {
            Ok(watch)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// The status of the process, as `wait` gives it.
    ///
    /// # Errors
    /// When the kernel does not say.
    pub fn wait(&self) -> io::Result<c_int> {
        loop {
            // SAFETY: an all-zero event is valid, and there is room for the one that is asked for.
            let (count, event) = unsafe {
                let mut event: libc::kevent = std::mem::zeroed();
                let queue = self.0.as_raw_fd();
                let count = libc::kevent(queue, ptr::null(), 0, &raw mut event, 1, ptr::null());
                (count, event)
            };
            if count == 1 && event.flags & libc::EV_ERROR == 0 {
                return c_int::try_from(event.data).map_err(|_| ErrorKind::InvalidData.into());
            }
            let error = io::Error::last_os_error();
            if count < 0 && error.kind() == ErrorKind::Interrupted {
                continue;
            }
            return Err(error);
        }
    }
}

/// Where the kernel loaded the program of a process from.
pub fn program(pid: u32) -> Option<PathBuf> {
    let mut path = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE.try_into().ok()?];
    let size = u32::try_from(path.len()).ok()?;
    let pid = c_int::try_from(pid).ok()?;
    // SAFETY: the system writes at most this many bytes, and says how many.
    let length = unsafe { libc::proc_pidpath(pid, path.as_mut_ptr().cast(), size) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(OsString::from_vec(path).into())
}

/// The processes that run this program, which is given by its real path.
pub fn running(program: &Path) -> Vec<u32> {
    // SAFETY: without a place the system only says how many there are.
    let count = unsafe { libc::proc_listallpids(ptr::null_mut(), 0) };
    // Some may start meanwhile.
    let mut pids = vec![0 as c_int; usize::try_from(count).unwrap_or_default() + 64];
    let size = c_int::try_from(size_of_val(pids.as_slice())).unwrap_or_default();
    // SAFETY: the system writes at most this many bytes, and says how many processes there are.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), size) };
    pids.truncate(usize::try_from(count).unwrap_or_default());
    pids.into_iter()
        .filter_map(|pid| u32::try_from(pid).ok())
        .filter(|pid| self::program(*pid).is_some_and(|running| running == program))
        .collect()
}

/// Shows a text in a window of the system's own, and does not wait for an answer. A notification would need an
/// application and a permission that the user may not have given.
///
/// # Errors
/// When macOS does not show it.
pub fn show_notice(title: &str, message: &str) -> io::Result<()> {
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFUserNotificationDisplayNotice(
            timeout: f64,
            flags: usize,
            icon: *const c_void,
            sound: *const c_void,
            localization: *const c_void,
            header: *const NSString,
            message: *const NSString,
            button: *const c_void,
        ) -> i32;
    }
    const NOTE: usize = 1;
    let (title, message) = (NSString::from_str(title), NSString::from_str(message));
    // SAFETY: the two texts are valid during the call (`NSString` and `CFString` are the same), and the rest may be
    // nothing. No timeout means that it stays until the user closes it.
    let status = unsafe {
        CFUserNotificationDisplayNotice(
            0.0,
            NOTE,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            &raw const *title,
            &raw const *message,
            ptr::null(),
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!("macOS answers {status}")))
    }
}
