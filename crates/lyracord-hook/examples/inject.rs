//! Test library for `tests/hook/inject.rs`: loaded into a program at start, it hooks the
//! program's `lyracord_app_compute` before `main` runs, so no other thread exists yet.
#![allow(unsafe_code)]

use std::sync::OnceLock;

use lyracord_hook::{Function, Hook, OutsideJumps, Target, abort_on_unwind};

type Compute = extern "C" fn(i64) -> i64;

static HOOK: OnceLock<Hook<Compute>> = OnceLock::new();

extern "C" fn detour(x: i64) -> i64 {
    HOOK.get()
        .map_or(0, |hook| abort_on_unwind(|| (hook.original())(x)))
        + 1000
}

extern "C" fn start() {
    let Some(len) = std::env::var("LYRACORD_HOOK_LEN")
        .ok()
        .and_then(|len| len.parse().ok())
    else {
        return;
    };
    // SAFETY: dlsym only reads the loaded images' symbol tables.
    let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"lyracord_app_compute".as_ptr()) };
    if symbol.is_null() {
        eprintln!("inject: lyracord_app_compute is not exported");
        return;
    }
    // SAFETY: the program defines lyracord_app_compute as `long long (long long)`.
    let compute = unsafe { Compute::from_address(symbol.addr()) };
    // SAFETY: the program's only other function, main, enters lyracord_app_compute by calling it.
    let target = Target::new(compute, len, unsafe { OutsideJumps::searched(&[]) });
    // SAFETY: this runs in a library initializer before main: no other thread runs the program,
    // and the length comes from the program's symbol table.
    match unsafe { Hook::install(target, detour) } {
        Ok(hook) => {
            if HOOK.set(hook).is_err() {
                eprintln!("inject: started twice");
            }
        }
        Err(error) => eprintln!("inject: {error}"),
    }
}

#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static START: extern "C" fn() = start;
