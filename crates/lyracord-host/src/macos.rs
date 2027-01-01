//! What macOS says about this process.

use std::ffi::{c_int, c_void};
use std::mem;
use std::os::unix::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

/// Where the kernel loaded the program from, whatever it was called by.
pub(crate) fn program() -> Option<PathBuf> {
    let mut path = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE.try_into().ok()?];
    let size = u32::try_from(path.len()).ok()?;
    // SAFETY: the system writes at most this many bytes, and says how many.
    let length = unsafe { libc::proc_pidpath(libc::getpid(), path.as_mut_ptr().cast(), size) };
    path.truncate(usize::try_from(length).ok().filter(|length| *length > 0)?);
    Some(std::ffi::OsString::from_vec(path).into())
}

/// The hash by which the kernel knows the code of this process, in hexadecimal digits.
pub(crate) fn code() -> Option<String> {
    unsafe extern "C" {
        fn csops(pid: c_int, operation: u32, data: *mut c_void, size: usize) -> c_int;
    }
    const CS_OPS_CDHASH: u32 = 5;
    let mut hash = [0_u8; 20];
    // SAFETY: this operation writes exactly these 20 bytes.
    let failed = unsafe { csops(0, CS_OPS_CDHASH, hash.as_mut_ptr().cast(), hash.len()) };
    (failed == 0).then(|| hash.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub(crate) fn threads() -> Option<usize> {
    // SAFETY: an all-zero value is valid, and the system fills in one of this size.
    let task = unsafe {
        let mut task: libc::proc_taskinfo = mem::zeroed();
        let size = c_int::try_from(size_of_val(&task)).ok()?;
        let place = (&raw mut task).cast();
        let written = libc::proc_pidinfo(libc::getpid(), libc::PROC_PIDTASKINFO, 0, place, size);
        (written == size).then_some(task)?
    };
    usize::try_from(task.pti_threadnum).ok()
}

/// The thread that runs the constructor, and later the event loop.
static MAIN: OnceLock<libc::mach_port_t> = OnceLock::new();

/// Called by the constructor.
pub(crate) fn remember_main_thread() {
    // SAFETY: names the running thread.
    MAIN.get_or_init(|| unsafe { libc::pthread_mach_thread_np(libc::pthread_self()) });
}

/// A number that grows while the event loop runs: the processor time of the main thread, as it was when that thread
/// was last seen asleep. In a lock it gets no more time, and in an endless loop it does not sleep. macOS does not say
/// how often one thread went to sleep.
pub(crate) fn wakeups() -> Option<u64> {
    static LAST: AtomicU64 = AtomicU64::new(0);
    // SAFETY: an all-zero value is valid, and the system fills in as much of it as `count` says.
    let thread = unsafe {
        let mut thread: libc::thread_basic_info = mem::zeroed();
        let mut count = libc::THREAD_BASIC_INFO_COUNT;
        let place = (&raw mut thread).cast();
        let kind = libc::THREAD_BASIC_INFO as libc::thread_flavor_t;
        let status = libc::thread_info(*MAIN.get()?, kind, place, &raw mut count);
        (status == libc::KERN_SUCCESS).then_some(thread)?
    };
    if thread.run_state == libc::TH_STATE_WAITING {
        let time = |time: libc::time_value_t| {
            u64::try_from(i64::from(time.seconds) * 1_000_000 + i64::from(time.microseconds))
        };
        let used = time(thread.user_time).ok()? + time(thread.system_time).ok()?;
        LAST.store(used, Ordering::Relaxed);
    }
    Some(LAST.load(Ordering::Relaxed))
}

/// Asks the copy's guard to call this before the client ends with `_exit`. Without a guard, as in a test, the
/// launcher still learns how the process ended.
pub(crate) fn call_at_end(call: extern "C" fn(c_int)) {
    // SAFETY: looks a name up. The guard has this function with this type, and stays loaded.
    unsafe {
        let found = libc::dlsym(libc::RTLD_DEFAULT, c"lyracord_guard_at_end".as_ptr());
        if !found.is_null() {
            let ask = mem::transmute::<*mut c_void, extern "C" fn(extern "C" fn(c_int))>(found);
            ask(call);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::mpsc::channel;
    use std::{env, fs, thread};

    use super::*;

    #[test]
    fn the_process_is_known_by_its_file_and_its_code() {
        let own = fs::canonicalize(env::current_exe().unwrap()).unwrap();
        assert_eq!(program(), Some(own.clone()));
        let shown = Command::new("/usr/bin/codesign")
            .args(["--display", "--verbose=4"])
            .arg(own)
            .output()
            .unwrap();
        let shown = String::from_utf8(shown.stderr).unwrap();
        let line = format!("CDHash={}", code().unwrap());
        assert!(shown.lines().any(|known| known == line), "{shown}");
    }

    #[test]
    fn a_new_thread_is_counted() {
        // Other tests start threads too, so only a difference that they cannot make counts.
        const MORE: usize = 64;
        let before = threads().unwrap();
        let (sender, receiver) = channel::<()>();
        let receiver = std::sync::Mutex::new(receiver);
        thread::scope(|scope| {
            for _ in 0..MORE {
                scope.spawn(|| receiver.lock().unwrap().recv().unwrap_err());
            }
            let now = threads().unwrap();
            drop(sender);
            assert!(
                now >= before.saturating_sub(MORE / 2) + MORE,
                "{before} {now}"
            );
        });
    }

    /// In a process of its own, because there is one main thread to remember.
    #[test]
    #[ignore = "started by the next test"]
    fn event_loop() {
        remember_main_thread();
        let (wake, woken) = channel::<bool>();
        let (say, said) = channel();
        let observer = thread::spawn(move || {
            let grows = |looks| {
                let before = wakeups().unwrap();
                // A millisecond apart.
                (0..looks).any(|_| {
                    thread::sleep(std::time::Duration::from_millis(1));
                    wakeups().unwrap() > before
                })
            };
            wake.send(false).unwrap();
            let runs = grows(2000);
            wake.send(true).unwrap();
            let () = said.recv().unwrap();
            // It falls asleep once more, and that counts once.
            grows(300);
            let hangs = !grows(300);
            println!("runs {runs} hangs {hangs}");
            std::process::exit(0);
        });
        // An event loop that does a little work each time it wakes.
        while !woken.try_recv().unwrap_or(false) {
            (0..20_000_u32).for_each(|number| drop(std::hint::black_box(number.to_string())));
            thread::sleep(std::time::Duration::from_millis(1));
        }
        say.send(()).unwrap();
        observer.join().unwrap();
    }

    #[test]
    fn a_running_event_loop_differs_from_a_hanging_one() {
        let output = Command::new(env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "--nocapture",
                "macos::tests::event_loop",
            ])
            .output()
            .unwrap();
        let output = String::from_utf8(output.stdout).unwrap();
        assert!(output.contains("runs true hangs true"), "{output}");
    }

    #[test]
    fn the_name_of_the_guards_function_is_looked_up_without_harm() {
        extern "C" fn never(_: c_int) {
            unreachable!();
        }
        call_at_end(never);
    }
}
