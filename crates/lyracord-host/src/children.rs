//! What the programs get that the client starts.
//!
//! The client keeps `LD_PRELOAD` as it was started with. A program that inherited it would load the library
//! too, and one that brings an older C library, or another one, would not even start. So the library stands
//! in the place of the functions with which the client and its media library start programs, and leaves itself
//! out of the list that the new program gets. The client's own environment is never changed by that.
//!
//! The client's session bus is another thing that they do not get: it ends with the client. They get the
//! user's own back, see [`lyracord_core::session`].
//!
//! Two kinds of programs keep everything as it is. Those of the client's own package, such as its crash handler,
//! see what the client sees, because Lyracord does not hide from the client's reports. And whatever is told
//! the path of the client is about to start it again.
//!
//! Started in another way, a program inherits the list. Then rule 1 of the crate holds in it.

use std::ffi::{CStr, CString, OsStr, c_char, c_int};
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::sync::OnceLock;

use lyracord_core::session;

type Spawn = unsafe extern "C" fn(
    *mut libc::pid_t,
    *const c_char,
    *const libc::posix_spawn_file_actions_t,
    *const libc::posix_spawnattr_t,
    *const *mut c_char,
    *const *mut c_char,
) -> c_int;
type Exec = unsafe extern "C" fn(*const c_char, *const *const c_char) -> c_int;

const VARIABLE: &str = "LD_PRELOAD";

/// The functions of the system.
struct System {
    spawn: Option<Spawn>,
    spawnp: Option<Spawn>,
    execvp: Option<Exec>,
}

/// More variables than are ever changed. After a fork there is no memory to ask for.
const MOST_CHANGES: usize = 8;

/// A variable that other programs get with another value.
struct Change {
    /// The variable with its value, as the client got it.
    entry: CString,
    /// The same with the value for the others, and nothing when they do not get the variable.
    others: Option<CString>,
}

/// What is changed, and for whom. Only set in the client.
struct Rule {
    changes: Vec<Change>,
    /// The folder of the client's package.
    package: Vec<u8>,
}

static SYSTEM: OnceLock<System> = OnceLock::new();
static RULE: OnceLock<Rule> = OnceLock::new();

/// Looks the functions up while that is safe: after a fork it is not. The library does this in every program,
/// because it stands in their place there too.
pub(crate) fn find_system_functions() {
    SYSTEM.get_or_init(|| {
        // SAFETY: only looks a name up, behind this library in the order of the system's loader.
        let find = |name: &CStr| unsafe { libc::dlsym(libc::RTLD_NEXT, name.as_ptr()) };
        // SAFETY: the system documents these functions with these types; an address of zero is `None`.
        unsafe {
            System {
                spawn: std::mem::transmute::<*mut libc::c_void, Option<Spawn>>(find(
                    c"posix_spawn",
                )),
                spawnp: std::mem::transmute::<*mut libc::c_void, Option<Spawn>>(find(
                    c"posix_spawnp",
                )),
                execvp: std::mem::transmute::<*mut libc::c_void, Option<Exec>>(find(c"execvp")),
            }
        }
    });
}

/// From now on programs outside `package` get neither `library` nor the client's session bus.
pub(crate) fn leave_out(library: &Path, package: &Path) {
    let mut changes: Vec<_> = without(library).into_iter().collect();
    for (name, users) in session::users_own(|name| std::env::var_os(name)) {
        let others = match users {
            Some(users) => entry(name, users.as_bytes()).map(Some),
            None => Some(None),
        };
        let known = std::env::var_os(name).and_then(|value| entry(name, value.as_bytes()));
        changes.extend(
            known
                .zip(others)
                .map(|(entry, others)| Change { entry, others }),
        );
    }
    changes.truncate(MOST_CHANGES);
    if !changes.is_empty() {
        let _ = RULE.set(Rule {
            changes,
            package: package.as_os_str().as_bytes().to_vec(),
        });
    }
}

fn entry(name: &str, value: &[u8]) -> Option<CString> {
    CString::new([name.as_bytes(), b"=", value].concat()).ok()
}

/// The list of libraries without this one.
fn without(library: &Path) -> Option<Change> {
    let value = std::env::var_os(VARIABLE)?;
    let is_own = |entry: &[u8]| {
        fs::canonicalize(OsStr::from_bytes(entry)).is_ok_and(|entry| entry == library)
    };
    // The system's loader splits at both.
    let entries = value.as_bytes().split(|byte| matches!(byte, b':' | b' '));
    let others: Vec<_> = entries
        .filter(|entry| !entry.is_empty() && !is_own(entry))
        .collect();
    Some(Change {
        entry: entry(VARIABLE, value.as_bytes())?,
        others: if others.is_empty() {
            None
        } else {
            Some(entry(VARIABLE, &others.join(&b':'))?)
        },
    })
}

impl Rule {
    /// Whether the program keeps everything.
    ///
    /// # Safety
    /// `file` is a text and `arguments` a list of texts, each ended by a zero.
    unsafe fn spares(&self, file: *const c_char, arguments: *const *const c_char) -> bool {
        let names_package = |text: *const c_char| {
            // SAFETY: the caller gives texts.
            let text = unsafe { CStr::from_ptr(text) }.to_bytes();
            let mut parts = text.windows(self.package.len());
            parts.any(|part| part == self.package)
        };
        let mut next = arguments;
        // SAFETY: as above; the list is read up to its end.
        unsafe {
            while !next.is_null() && !(*next).is_null() {
                if names_package(*next) {
                    return true;
                }
                next = next.add(1);
            }
        }
        !file.is_null() && names_package(file)
    }

    /// What becomes of a variable, if it is one that is changed.
    ///
    /// # Safety
    /// `entry` is a text.
    unsafe fn change(&self, entry: *const c_char) -> Option<&Change> {
        // SAFETY: passed on.
        let entry = unsafe { CStr::from_ptr(entry) };
        self.changes
            .iter()
            .find(|change| change.entry.as_c_str() == entry)
    }
}

/// The function of the system, with an environment for the program it starts.
///
/// # Safety
/// As for the function of the system.
#[doc(hidden)]
pub unsafe fn spawn(
    searches: bool,
    pid: *mut libc::pid_t,
    file: *const c_char,
    actions: *const libc::posix_spawn_file_actions_t,
    attributes: *const libc::posix_spawnattr_t,
    arguments: *const *mut c_char,
    environment: *const *mut c_char,
) -> c_int {
    find_system_functions();
    let system = SYSTEM.get();
    let system = system.and_then(|system| {
        if searches {
            system.spawnp
        } else {
            system.spawn
        }
    });
    let Some(system) = system else {
        return libc::ENOSYS;
    };
    // SAFETY: everything is passed on as the caller gave it, or as a new list of the same texts.
    unsafe {
        let rule = RULE.get().filter(|_| !environment.is_null());
        let Some(rule) = rule.filter(|rule| !rule.spares(file, arguments.cast())) else {
            return system(pid, file, actions, attributes, arguments, environment);
        };
        let mut list = Vec::new();
        let mut next = environment;
        while !(*next).is_null() {
            match rule.change(*next) {
                None => list.push(*next),
                Some(change) => {
                    let others = change.others.as_ref();
                    list.extend(others.map(|others| others.as_ptr().cast_mut()));
                }
            }
            next = next.add(1);
        }
        list.push(ptr::null_mut());
        system(pid, file, actions, attributes, arguments, list.as_ptr())
    }
}

/// The function of the system, with an environment for the program that takes this process over. Called in a
/// new process that has no memory of its own to ask for, so it changes the list in place.
///
/// # Safety
/// As for the function of the system.
#[doc(hidden)]
pub unsafe fn execvp(file: *const c_char, arguments: *const *const c_char) -> c_int {
    unsafe extern "C" {
        static mut environ: *mut *mut c_char;
    }
    find_system_functions();
    let Some(system) = SYSTEM.get().and_then(|system| system.execvp) else {
        // SAFETY: sets the error of this thread.
        unsafe { *libc::__errno_location() = libc::ENOSYS };
        return -1;
    };
    // SAFETY: as for the function of the system, which reads the same list. After its return, so after a
    // failure, the list is as it was.
    unsafe {
        let list = environ;
        let rule = RULE.get().filter(|_| !list.is_null());
        let Some(rule) = rule.filter(|rule| !rule.spares(file, arguments)) else {
            return system(file, arguments);
        };
        let mut length = 0;
        while !(*list.add(length)).is_null() {
            length += 1;
        }
        // Each place that is written to, with what was there.
        let mut before = [(0, ptr::null_mut()); 2 * MOST_CHANGES];
        let mut count = 0;
        let mut set = |place: usize, entry: *mut c_char| {
            before[count] = (place, *list.add(place));
            count += 1;
            *list.add(place) = entry;
        };
        let mut place = 0;
        let mut changes = 0;
        while place < length && changes < MOST_CHANGES {
            let Some(change) = rule.change(*list.add(place)) else {
                place += 1;
                continue;
            };
            changes += 1;
            if let Some(others) = &change.others {
                set(place, others.as_ptr().cast_mut());
                place += 1;
            } else {
                // The last one takes its place, and is looked at next.
                length -= 1;
                set(place, *list.add(length));
                set(length, ptr::null_mut());
            }
        }
        let failed = system(file, arguments);
        for (place, entry) in before[..count].iter().rev() {
            *list.add(*place) = *entry;
        }
        failed
    }
}
