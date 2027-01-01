//! When a start counts as healthy.

#[cfg(target_os = "linux")]
use std::fs;
use std::time::Duration;

/// The event loop of the client is seen from outside: its thread goes to sleep and wakes up again. A
/// thread that hangs in a lock or in an endless loop does not.
#[derive(Debug)]
pub(crate) struct Health {
    after: Duration,
    wakeups: Option<u64>,
    is_healthy: bool,
}

impl Health {
    pub fn new(after: Duration) -> Self {
        Self {
            after,
            wakeups: None,
            is_healthy: false,
        }
    }

    /// `elapsed` since the start, and how often the main thread went to sleep, or `None` where the
    /// system does not say. True once: when the client has just proven to be healthy.
    pub fn observe(&mut self, elapsed: Duration, wakeups: Option<u64>) -> bool {
        let runs = match (self.wakeups, wakeups) {
            (_, None) => true,
            (None, Some(_)) => false,
            (Some(before), Some(now)) => now > before,
        };
        self.wakeups = wakeups;
        let is_new = !self.is_healthy && runs && elapsed >= self.after;
        self.is_healthy |= is_new;
        is_new
    }
}

#[cfg(target_os = "macos")]
pub(crate) use crate::macos::wakeups;

/// How often the main thread of this process went to sleep.
#[cfg(target_os = "linux")]
pub(crate) fn wakeups() -> Option<u64> {
    let status =
        fs::read_to_string(format!("/proc/self/task/{}/status", std::process::id())).ok()?;
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("voluntary_ctxt_switches:"))?;
    line.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFTER: Duration = Duration::from_secs(30);

    fn at(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn healthy_after_thirty_seconds_of_a_running_event_loop_and_only_once() {
        let mut health = Health::new(AFTER);
        assert!(!health.observe(at(0), Some(1)));
        assert!(!health.observe(at(29), Some(500)));
        assert!(health.observe(at(30), Some(501)));
        assert!(!health.observe(at(31), Some(502)));
    }

    #[test]
    fn a_hanging_event_loop_is_not_healthy_until_it_goes_on() {
        let mut health = Health::new(AFTER);
        for seconds in 0..600 {
            assert!(!health.observe(at(seconds), Some(7)));
        }
        assert!(health.observe(at(600), Some(8)));
    }

    #[test]
    fn time_alone_decides_where_the_system_does_not_say() {
        let mut health = Health::new(AFTER);
        assert!(!health.observe(at(29), None));
        assert!(health.observe(at(30), None));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn the_system_counts_the_main_thread() {
        assert!(wakeups().is_some());
    }
}
