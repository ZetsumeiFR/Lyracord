//! What the client and its helpers get to know about folders. See point 2 of the crate.

use std::ffi::{CStr, CString, c_char, c_int};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::OnceLock;

use lyracord_guard::TASK;
use lyracord_guard::apart::WEB;

use crate::web;

type Texts = *const *mut c_char;
type Spawn = unsafe extern "C" fn(
    *mut libc::pid_t,
    *const c_char,
    *const libc::posix_spawn_file_actions_t,
    *const libc::posix_spawnattr_t,
    Texts,
    Texts,
) -> c_int;
type Exec = unsafe extern "C" fn(*const c_char, *const *const c_char) -> c_int;

/// A program that a new process turns into cannot ask for memory first, so there is a limit.
const MOST: usize = 1024;

struct Answer {
    name: CString,
    /// `NAME=value`. `None` for a variable that the client does not get to see.
    entry: Option<CString>,
}

struct Answers {
    answers: Vec<Answer>,
    /// The names of the copy's folder, each with a slash.
    places: Vec<Vec<u8>>,
    /// The copy's program, and the variable that asks it for a web helper.
    program: CString,
    web: CString,
}

static ANSWERS: OnceLock<Answers> = OnceLock::new();

replace! {
    GETENV: unsafe extern "C" fn(*const c_char) -> *mut c_char = getenv => libc::getenv;
    SPAWN: Spawn = spawn => libc::posix_spawn;
    SPAWNP: Spawn = spawnp => libc::posix_spawnp;
    EXECV: Exec = execv => libc::execv;
    EXECVP: Exec = execvp => libc::execvp;
}

/// From now on. `None` when a name or a value cannot be one.
pub fn answer(
    variables: &[(String, String)],
    hidden: &[String],
    places: &[PathBuf],
    program: &Path,
) -> Option<()> {
    let text = |text: &str| CString::new(text).ok();
    let visible = variables.iter().map(|(name, value)| {
        Some(Answer {
            name: text(name)?,
            entry: Some(text(&format!("{name}={value}"))?),
        })
    });
    let hidden = hidden.iter().map(|name| {
        Some(Answer {
            name: text(name)?,
            entry: None,
        })
    });
    let answers = visible.chain(hidden).collect::<Option<Vec<_>>>()?;
    let places = places.iter();
    let places = places.map(|place| [place.as_os_str().as_bytes(), b"/"].concat());
    let places = places.collect();
    let known = Answers {
        answers,
        places,
        program: CString::new(program.as_os_str().as_bytes()).ok()?,
        web: text(&format!("{TASK}={WEB}"))?,
    };
    ANSWERS.set(known).ok()
}

/// Called at any time and from any thread, also before this library is ready.
unsafe extern "C" fn getenv(name: *const c_char) -> *mut c_char {
    if let Some(known) = ANSWERS.get()
        && !name.is_null()
    {
        // SAFETY: the caller gives a text.
        let asked = unsafe { CStr::from_ptr(name) };
        if let Some(answer) = known
            .answers
            .iter()
            .find(|one| one.name.as_c_str() == asked)
        {
            return match &answer.entry {
                // SAFETY: the value begins behind the name and the sign, and is never freed.
                Some(entry) => unsafe { entry.as_ptr().add(asked.to_bytes().len() + 1).cast_mut() },
                None => ptr::null_mut(),
            };
        }
    }
    // SAFETY: passed on.
    unsafe { libc::getenv(name) }
}

impl Answers {
    /// Whether the program belongs to the copy. Any other one gets the user's own environment.
    ///
    /// # Safety
    /// `file` is a text, or nothing.
    unsafe fn has(&self, file: *const c_char) -> bool {
        if file.is_null() {
            return false;
        }
        // SAFETY: as said.
        let file = unsafe { CStr::from_ptr(file) }.to_bytes();
        self.places.iter().any(|place| file.starts_with(place))
    }

    /// The list with the answers and `more` in it. `None` when it is too long. Takes no memory.
    ///
    /// # Safety
    /// `list` is a list of texts that ends with nothing.
    unsafe fn environment(&self, list: Texts, more: &[&CStr]) -> Option<[*mut c_char; MOST]> {
        let mut new = [ptr::null_mut(); MOST];
        let mut count = 0;
        let mut add = |entry| {
            // One place stays empty, for the end of the list.
            let place = new[..MOST - 1].get_mut(count)?;
            *place = entry;
            count += 1;
            Some(())
        };
        for entry in more {
            add(entry.as_ptr().cast_mut())?;
        }
        for answer in &self.answers {
            if let Some(entry) = &answer.entry {
                add(entry.as_ptr().cast_mut())?;
            }
        }
        let mut next = list;
        // SAFETY: the list is read up to its end.
        unsafe {
            while !next.is_null() && !(*next).is_null() {
                let entry = CStr::from_ptr(*next).to_bytes();
                let is_answered = self.answers.iter().any(|answer| {
                    let rest = entry.strip_prefix(answer.name.to_bytes());
                    rest.is_some_and(|rest| rest.first() == Some(&b'='))
                });
                if !is_answered {
                    add(*next)?;
                }
                next = next.add(1);
            }
        }
        Some(new)
    }
}

macro_rules! spawn {
    ($name:ident, $system:path) => {
        unsafe extern "C" fn $name(
            pid: *mut libc::pid_t,
            file: *const c_char,
            actions: *const libc::posix_spawn_file_actions_t,
            attributes: *const libc::posix_spawnattr_t,
            arguments: Texts,
            environment: Texts,
        ) -> c_int {
            // SAFETY: everything is as the caller gave it, or a new list of the same texts.
            unsafe {
                let Some(known) = ANSWERS.get().filter(|known| known.has(file)) else {
                    return $system(pid, file, actions, attributes, arguments, environment);
                };
                // A web helper that sets up a sandbox of its own is started by the copy's program. See `web`.
                let helper = web::has_own_sandbox(arguments)
                    .then(|| web::entry(CStr::from_ptr(file)))
                    .flatten();
                let (file, new) = match &helper {
                    Some(helper) => (
                        known.program.as_ptr(),
                        known.environment(environment, &[&known.web, helper]),
                    ),
                    None => (file, known.environment(environment, &[])),
                };
                let list = new.as_ref().map_or(environment, |new| new.as_ptr());
                $system(pid, file, actions, attributes, arguments, list)
            }
        }
    };
}

spawn!(spawn, libc::posix_spawn);
spawn!(spawnp, libc::posix_spawnp);

/// A program of the copy is named with its whole path, so it need not be searched.
unsafe fn exec(system: Exec, file: *const c_char, arguments: *const *const c_char) -> c_int {
    // SAFETY: as in `spawn`.
    unsafe {
        let known = ANSWERS.get().filter(|known| known.has(file));
        match known.and_then(|known| known.environment(*libc::_NSGetEnviron(), &[])) {
            Some(new) => libc::execve(file, arguments, new.as_ptr().cast()),
            None => system(file, arguments),
        }
    }
}

unsafe extern "C" fn execv(file: *const c_char, arguments: *const *const c_char) -> c_int {
    // SAFETY: passed on.
    unsafe { exec(libc::execv, file, arguments) }
}

unsafe extern "C" fn execvp(file: *const c_char, arguments: *const *const c_char) -> c_int {
    // SAFETY: passed on.
    unsafe { exec(libc::execvp, file, arguments) }
}
