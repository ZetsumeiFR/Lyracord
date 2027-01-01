//! The dynamic library that Phoenix loads.

#![allow(unsafe_code)]

#[cfg(feature = "qa")]
mod qa;

use lyracord_host::Options;

#[cfg(not(feature = "qa"))]
static OPTIONS: Options = Options::shipped(&lyracord_host::NoProbe);
#[cfg(feature = "qa")]
static OPTIONS: Options = Options::shipped(&qa::Switches);

extern "C" fn start() {
    lyracord_host::enter(&OPTIONS);
}

lyracord_host::replace_system_functions!();

/// The system calls this when it has loaded the library, before the client's own code.
#[used]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
#[cfg_attr(target_os = "macos", unsafe(link_section = "__DATA,__mod_init_func"))]
static START: extern "C" fn() = start;
