//! Stands between the client's copy on macOS and the system, in every start: with Lyracord, with `--vanilla`, in
//! recovery, from the Dock, and when the client starts itself again.
//!
//! The copy's program names this library in its own list of libraries, so the system does not start the program
//! without it. It does six things, and nothing of the client's code is changed for them:
//!
//! 1. **A sign-in of its own.** It takes the place of the keychain functions. The client names its record the same
//!    in the copy and in a regular Discord, and macOS lets any program of the user write over such a record without
//!    a question. So no request passes as it came; see `lyracord_guard::rule`.
//! 2. **Folders of its own.** It answers when the client asks for `HOME` or its data folder, and adds the answers to the
//!    environment of the client's own helpers. The environment itself stays the user's: every program that the client
//!    opens gets a copy of it, and a regular Discord would otherwise start with the data of this one.
//! 3. **Lyracord's library** is loaded from a link beside the copy, if the launcher left one there. Whatever is wrong
//!    with it, the client starts.
//! 4. **The end.** The client ends with `_exit`, which runs nothing, so Lyracord's library can ask to be called first.
//! 5. **The links** of Discord stay with the program that the user has for them; see `links`.
//!
//! 6. **A small sandbox** that keeps the client and its helpers away from the files, the settings and the keychain
//!    record of a regular Discord; see `lyracord_guard::apart`.
//!
//! When the first two or the last cannot be had, the program ends with `lyracord_guard::REFUSED` before the client's code begins.
//!
//! Each copy names its records after its own code. A new copy gets them from the old one; see
//! `lyracord_guard::records`.
//!
//! On other systems this library is empty.

#![allow(unsafe_code)]

/// Lets a function of this library take the place of one of the system. The system's loader does that in every
/// library of the process, in those loaded later too, and for `dlsym`. Only this library still reaches the original.
#[cfg(target_os = "macos")]
macro_rules! replace {
    ($($name:ident: $function:ty = $by:path => $system:path;)*) => {
        $(
            #[used]
            #[unsafe(link_section = "__DATA,__interpose")]
            static $name: $crate::start::Replaced<$function> = $crate::start::Replaced {
                by: $by,
                system: $system,
            };
        )*
    };
}

#[cfg(target_os = "macos")]
mod apart;
#[cfg(target_os = "macos")]
mod cf;
#[cfg(target_os = "macos")]
mod ending;
#[cfg(target_os = "macos")]
mod keychain;
#[cfg(target_os = "macos")]
mod links;
#[cfg(target_os = "macos")]
mod notice;
#[cfg(target_os = "macos")]
mod security;
#[cfg(target_os = "macos")]
mod start;
#[cfg(target_os = "macos")]
mod store;
#[cfg(target_os = "macos")]
mod tasks;
#[cfg(target_os = "macos")]
mod user;
#[cfg(target_os = "macos")]
mod variables;
#[cfg(target_os = "macos")]
mod web;

/// Begins with `lyracord_guard::PREFIX`. The launcher looks for it in the file.
#[unsafe(no_mangle)]
pub static LYRACORD_GUARD: &str = concat!("lyracord-guard:", env!("LYRACORD_GUARD_SOURCES"), ";");
