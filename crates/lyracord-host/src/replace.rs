//! The functions of the system in whose place the library stands. See `ending` and `children`.

/// Puts functions of the library in the place of the system's: those that end the client and those that
/// start programs. Once, in the library that is loaded into the client.
#[macro_export]
macro_rules! replace_system_functions {
    () => {
        #[cfg(target_os = "linux")]
        mod system_functions {
            use std::ffi::{c_char, c_int};

            use $crate::replaced::{posix_spawn_file_actions_t, posix_spawnattr_t, spawn};

            #[unsafe(no_mangle)]
            pub extern "C" fn _exit(code: c_int) -> ! {
                $crate::exit_at_once(code)
            }

            /// # Safety
            /// As for the function of the system.
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn posix_spawn(
                pid: *mut c_int,
                file: *const c_char,
                actions: *const posix_spawn_file_actions_t,
                attributes: *const posix_spawnattr_t,
                arguments: *const *mut c_char,
                environment: *const *mut c_char,
            ) -> c_int {
                // SAFETY: passed on.
                unsafe {
                    spawn(
                        false,
                        pid,
                        file,
                        actions,
                        attributes,
                        arguments,
                        environment,
                    )
                }
            }

            /// # Safety
            /// As for the function of the system.
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn posix_spawnp(
                pid: *mut c_int,
                file: *const c_char,
                actions: *const posix_spawn_file_actions_t,
                attributes: *const posix_spawnattr_t,
                arguments: *const *mut c_char,
                environment: *const *mut c_char,
            ) -> c_int {
                // SAFETY: passed on.
                unsafe { spawn(true, pid, file, actions, attributes, arguments, environment) }
            }

            /// # Safety
            /// As for the function of the system.
            #[unsafe(no_mangle)]
            pub unsafe extern "C" fn execvp(
                file: *const c_char,
                arguments: *const *const c_char,
            ) -> c_int {
                // SAFETY: passed on.
                unsafe { $crate::replaced::execvp(file, arguments) }
            }
        }
    };
}
