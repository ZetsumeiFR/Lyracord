//! What the system says about itself.

use std::time::Duration;

#[cfg(target_os = "linux")]
pub use linux::{boot_id, uptime};
#[cfg(target_os = "macos")]
pub use macos::{boot_id, uptime};

#[cfg(target_os = "linux")]
mod linux {
    use std::fs;

    use super::Duration;

    /// Which start of the computer this is. Empty where the system does not say: then an end that
    /// nobody saw counts as a kill, not as a power cut.
    pub fn boot_id() -> String {
        fs::read_to_string("/proc/sys/kernel/random/boot_id")
            .map(|id| id.trim().to_owned())
            .unwrap_or_default()
    }

    /// Since the start of the computer, sleep included. Unlike the clock, nobody sets it back. Zero where the
    /// system does not say.
    pub fn uptime() -> Duration {
        let text = fs::read_to_string("/proc/uptime").unwrap_or_default();
        let seconds = text
            .split(['.', ' '])
            .next()
            .and_then(|text| text.parse().ok());
        Duration::from_secs(seconds.unwrap_or_default())
    }
}

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "macOS says this only through its C functions")]
mod macos {
    use std::ptr;

    use super::Duration;

    /// As on Linux.
    pub fn boot_id() -> String {
        let mut text = [0_u8; 64];
        let mut length = text.len();
        // SAFETY: the system writes at most `length` bytes, and says how many.
        let failed = unsafe {
            libc::sysctlbyname(
                c"kern.bootsessionuuid".as_ptr(),
                text.as_mut_ptr().cast(),
                &raw mut length,
                ptr::null_mut(),
                0,
            )
        };
        let text = text.get(..length).filter(|_| failed == 0);
        let text = text.and_then(|text| text.split(|byte| *byte == 0).next());
        String::from_utf8_lossy(text.unwrap_or_default()).into_owned()
    }

    /// As on Linux. This clock goes on while the computer sleeps.
    pub fn uptime() -> Duration {
        let mut time = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: the system writes one time.
        let failed = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &raw mut time) };
        let seconds = u64::try_from(time.tv_sec).ok().filter(|_| failed == 0);
        Duration::from_secs(seconds.unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_start_of_the_computer_has_a_name_and_an_age() {
        assert!(boot_id().len() >= 32, "{}", boot_id());
        assert_eq!(boot_id(), boot_id());
        assert!(uptime() > Duration::ZERO);
    }
}
