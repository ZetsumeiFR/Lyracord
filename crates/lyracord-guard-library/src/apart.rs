//! Sets up the sandbox of `lyracord_guard::apart` around this process, for good.

use std::ffi::{CString, c_char, c_int};
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr;

use lyracord_guard::apart::{Places, Regular, profile};

use crate::user;

#[cfg(not(feature = "qa"))]
const REGULAR: Regular = lyracord_guard::apart::DISCORD;
#[cfg(feature = "qa")]
const REGULAR: Regular = lyracord_guard::apart::STAND_IN;

type SetUp = unsafe extern "C" fn(*const c_char, u64, *mut *mut c_char) -> c_int;

/// `program` is the copy's program by its real name. `None` when this macOS does not let it be: then the client must
/// not start.
pub fn enter(program: &Path) -> Option<()> {
    let set_up = function()?;
    let folder = |which| fs::canonicalize(user::folder(which)?).ok();
    let home = fs::canonicalize(home()?).ok()?;
    let caches = folder(libc::_CS_DARWIN_USER_CACHE_DIR)?;
    let temporary = folder(libc::_CS_DARWIN_USER_TEMP_DIR)?;
    let places = Places {
        home: home.to_str()?,
        program: program.to_str()?,
        caches: caches.to_str()?,
        temporary: temporary.to_str()?,
    };
    let rules = CString::new(profile(&REGULAR, &places)?).ok()?;
    let mut error = ptr::null_mut();
    // SAFETY: the function has this type in Apple's header. The text lives until it returns. The one of an error is
    // never freed, because the process ends.
    let failed = unsafe { set_up(rules.as_ptr(), 0, &raw mut error) };
    (failed == 0).then_some(())
}

/// Apple's header has marked it as outdated since macOS 10.8, without another way for programs like this one, and
/// speaks only of ready-made rules. So it is looked up, and a macOS without it, or one that does not take our rules,
/// gives an answer instead of a crash.
fn function() -> Option<SetUp> {
    #[cfg(feature = "qa")]
    if std::env::var_os(lyracord_guard::QA_REFUSE).is_some_and(|what| what == "files") {
        return None;
    }
    // SAFETY: looks a name up. The type is the one of the header.
    unsafe {
        let found = libc::dlsym(libc::RTLD_DEFAULT, c"sandbox_init".as_ptr());
        (!found.is_null()).then(|| std::mem::transmute::<*mut libc::c_void, SetUp>(found))
    }
}

fn home() -> Option<PathBuf> {
    #[cfg(feature = "qa")]
    if let Some(home) = std::env::var_os(lyracord_guard::QA_HOME) {
        return Some(home.into());
    }
    user::home()
}
