//! What happens in the copy's program before the client's code begins.

use std::ffi::{CStr, CString, OsStr, c_int, c_void};
use std::os::unix::ffi::OsStrExt;
use std::panic::catch_unwind;
use std::path::{Path, PathBuf};
use std::{fs, mem};

use lyracord_guard::records::Task;
use lyracord_guard::{REFUSED, TASK, apart, settings};

use crate::cf::{self, CfRef};
use crate::{keychain, links, notice, tasks, variables, web};

/// A function of the system and the one that takes its place, as the system's loader reads it. See `replace`.
#[repr(C)]
pub struct Replaced<F> {
    pub by: F,
    pub system: F,
}

// SAFETY: holds addresses of functions, and is never changed.
unsafe impl<F> Sync for Replaced<F> {}

/// What the launcher wrote into the copy, which the signature covers.
struct Settings {
    variables: Vec<(String, String)>,
    hidden: Vec<String>,
    library: PathBuf,
}

impl Settings {
    fn read() -> Option<Self> {
        let entry = cf::main_bundle_entry(settings::ENTRY)?;
        let variables = entry.get(settings::VARIABLES)?;
        let hidden = entry.get(settings::HIDDEN)?;
        Some(Self {
            variables: variables
                .entries()?
                .into_iter()
                .map(|(name, value)| Some((name.text()?, value.text()?)))
                .collect::<Option<_>>()?,
            hidden: hidden
                .items()?
                .into_iter()
                .map(CfRef::text)
                .collect::<Option<_>>()?,
            library: entry.get(settings::LIBRARY)?.text()?.into(),
        })
    }
}

/// The system calls this when it has loaded the program's libraries, before the client's own code.
#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static START: extern "C" fn() = start;

extern "C" fn start() {
    let reason = match catch_unwind(prepare) {
        Ok(Ok(())) => return,
        Ok(Err(reason)) => reason,
        Err(_) => "Lyracord's part of it failed",
    };
    if std::env::var_os(TASK).is_some() {
        // The launcher reads it and tells the user.
        eprintln!("{reason}");
    } else {
        notice::show(reason);
    }
    // SAFETY: ends the process. Nothing of the client has run.
    unsafe { libc::_exit(REFUSED) }
}

fn prepare() -> Result<(), &'static str> {
    // Of the real environment: for this library nothing is replaced.
    let task = std::env::var_os(TASK);
    let package = package().ok_or("this copy does not know its own place")?;
    if task.as_ref().is_some_and(|task| task == apart::WEB) {
        web::turn_into_helper(&package);
        return Err("a part of it cannot be started");
    }
    if !keychain::is_replaced() {
        return Err("its sign-in cannot be kept apart from that of a regular Discord");
    }
    let settings = Settings::read().ok_or("this copy does not say where its data belongs")?;
    let program = std::env::current_exe()
        .and_then(fs::canonicalize)
        .map_err(|_| "this copy does not know its own place")?;
    // Before anything that could go wrong, and before whatever else this program is asked to do.
    crate::apart::enter(&program)
        .ok_or("this macOS does not let it be kept away from the files of a regular Discord")?;
    let places = places(package);
    variables::answer(&settings.variables, &settings.hidden, &places, &program)
        .ok_or("this copy does not say where its data belongs")?;
    if let Some(task) = task {
        let done = task
            .to_str()
            .and_then(Task::parse)
            .is_some_and(|task| tasks::run(task).is_ok());
        // SAFETY: as in `start`.
        unsafe { libc::_exit(c_int::from(!done)) }
    }
    links::keep();
    load(&settings.library);
    Ok(())
}

/// Whatever is wrong with the library, the client goes on without it. Without the link there is nothing to say: the
/// user wanted it so.
fn load(library: &Path) {
    if !library.is_symlink() {
        return;
    }
    let Ok(path) = CString::new(library.as_os_str().as_bytes()) else {
        return;
    };
    // SAFETY: the library is Lyracord's own, and the launcher has tried it.
    if unsafe { libc::dlopen(path.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) }.is_null() {
        // SAFETY: after a failure this gives a text, or nothing.
        let reason = unsafe { libc::dlerror() };
        let reason = (!reason.is_null())
            // SAFETY: as above; it is used before the next such call.
            .then(|| unsafe { CStr::from_ptr(reason) }.to_string_lossy());
        eprintln!(
            "note: Discord starts without Lyracord: {}",
            reason.unwrap_or_default()
        );
    }
}

/// The names of the copy's folder. Started through a link, the client knows itself and its helpers by another one than the
/// real one.
fn places(real: PathBuf) -> Vec<PathBuf> {
    let program = std::env::current_exe().ok();
    let called = program.and_then(|program| program.ancestors().nth(3).map(Path::to_path_buf));
    let called = called.filter(|called| {
        *called != real && fs::canonicalize(called).is_ok_and(|called| called == real)
    });
    [real].into_iter().chain(called).collect()
}

/// The folder of the copy's bundle: this library is in `Contents/Frameworks`.
fn package() -> Option<PathBuf> {
    // SAFETY: an all-zero `Dl_info` is valid, and `dladdr` only fills it in for an address inside this library.
    let name = unsafe {
        let mut info: libc::Dl_info = mem::zeroed();
        let own = (package as fn() -> Option<PathBuf>) as *const c_void;
        (libc::dladdr(own, &raw mut info) != 0 && !info.dli_fname.is_null())
            .then(|| CStr::from_ptr(info.dli_fname))?
    };
    let library = fs::canonicalize(OsStr::from_bytes(name.to_bytes())).ok()?;
    library.ancestors().nth(3).map(Path::to_path_buf)
}

/// The hash by which the kernel knows the code of this process, in hexadecimal digits.
pub fn code() -> Option<String> {
    unsafe extern "C" {
        fn csops(pid: c_int, operation: u32, data: *mut c_void, size: usize) -> c_int;
    }
    const CS_OPS_CDHASH: u32 = 5;
    let mut hash = [0_u8; 20];
    // SAFETY: this operation writes exactly these 20 bytes.
    let failed = unsafe { csops(0, CS_OPS_CDHASH, hash.as_mut_ptr().cast(), hash.len()) };
    (failed == 0).then(|| hash.iter().map(|byte| format!("{byte:02x}")).collect())
}
