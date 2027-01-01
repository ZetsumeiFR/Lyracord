//! Test library for `tests/hook/inject.rs` and for the signed copy of `lyracord-macos`: loaded into a program at
//! start, it hooks the program's `lyracord_app_compute`, and `lyracord_app_second` where there is one, before
//! `main` runs, so no other thread exists yet.
#![allow(unsafe_code)]

use std::ffi::CStr;
use std::sync::OnceLock;

use lyracord_hook::{Function, Hook, OutsideJumps, Target, abort_on_unwind};

type Compute = extern "C" fn(i64) -> i64;

static HOOK: OnceLock<Hook<Compute>> = OnceLock::new();
static SECOND: OnceLock<Hook<Compute>> = OnceLock::new();

fn original(hook: &OnceLock<Hook<Compute>>, x: i64) -> i64 {
    hook.get()
        .map_or(0, |hook| abort_on_unwind(|| (hook.original())(x)))
}

extern "C" fn detour(x: i64) -> i64 {
    original(&HOOK, x) + 1000
}

extern "C" fn second_detour(x: i64) -> i64 {
    original(&SECOND, x) + 2000
}

extern "C" fn start() {
    let Some(len) = std::env::var("LYRACORD_HOOK_LEN")
        .ok()
        .and_then(|len| len.parse().ok())
    else {
        return;
    };
    if !hook(c"lyracord_app_compute", len, detour, &HOOK) {
        eprintln!("inject: lyracord_app_compute is not exported");
    }
    hook(c"lyracord_app_second", len, second_detour, &SECOND);
}

/// False when the program does not export it. Each of them is `len` bytes long.
fn hook(name: &CStr, len: usize, detour: Compute, slot: &OnceLock<Hook<Compute>>) -> bool {
    // SAFETY: dlsym only reads the loaded images' symbol tables.
    let symbol = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    if symbol.is_null() {
        return false;
    }
    // SAFETY: the program defines each of them as `long long (long long)`.
    let compute = unsafe { Compute::from_address(symbol.addr()) };
    // SAFETY: the program enters them only by calling them.
    let target = Target::new(compute, len, unsafe { OutsideJumps::searched(&[]) });
    // SAFETY: this runs in a library initializer before main: no other thread runs the program,
    // and the length comes from the program's symbol table.
    match unsafe { Hook::install(target, detour) } {
        Ok(hook) => {
            if slot.set(hook).is_err() {
                eprintln!("inject: started twice");
            }
        }
        Err(error) => eprintln!("inject: {error}"),
    }
    true
}

#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static START: extern "C" fn() = start;
