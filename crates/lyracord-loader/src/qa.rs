//! Test switches in the environment, only with the cargo feature `qa`.
//!
//! - `LYRACORD_QA_ABORT=<step>` aborts the client there: `marked`, or the name of a site for the moment
//!   of its installation, also when the site is not ready. Both are inside the library's constructor,
//!   where the client's own crash reporter does not run yet, so nothing is reported to Discord.
//! - `LYRACORD_QA_MISSING=<site>,...` treats these sites as missing, and also `allocator`, `interface-thread`
//!   and `frame`, which sites share.
//! - `LYRACORD_QA_SELF_TEST=runtime` sends memory and work through the client once its interface runs, and
//!   writes the result to `status.json`. `waiting` does the same, and then always leaves some work waiting, for a client
//!   that ends with it.

use std::sync::OnceLock;

use lyracord_api::SiteId;
use lyracord_host::{Point, Probe, SharedId, Subject};

const ABORT: &str = "LYRACORD_QA_ABORT";
const MISSING: &str = "LYRACORD_QA_MISSING";
const SELF_TEST: &str = "LYRACORD_QA_SELF_TEST";

pub(crate) struct Switches;

fn has(variable: &str, name: &str) -> bool {
    std::env::var(variable).is_ok_and(|value| value.split(',').any(|one| one == name))
}

impl Probe for Switches {
    fn reach(&self, point: Point) {
        let name = match point {
            Point::Entered => {
                self.tests_runtime();
                return;
            }
            Point::Marked => "marked",
            Point::Installing(site) => site.as_str(),
            // Later than the constructor, where other threads may be writing the environment.
            Point::Resolved
            | Point::Installed
            | Point::Started
            | Point::Left
            | Point::FirstCall(_)
            | Point::Applied
            | Point::Busy
            | Point::Reported
            | Point::Healthy => return,
        };
        if has(ABORT, name) {
            std::process::abort();
        }
    }

    fn is_missing(&self, site: SiteId) -> bool {
        has(MISSING, site.as_str())
    }

    fn is_shared_missing(&self, shared: SharedId) -> bool {
        has(MISSING, shared.name())
    }

    fn tests_runtime(&self) -> bool {
        // Asked again and again, but read only once, before another thread may write the environment.
        static IS_ASKED: OnceLock<bool> = OnceLock::new();
        *IS_ASKED.get_or_init(|| has(SELF_TEST, "runtime") || self.keeps_work_waiting())
    }

    fn keeps_work_waiting(&self) -> bool {
        static IS_ASKED: OnceLock<bool> = OnceLock::new();
        *IS_ASKED.get_or_init(|| has(SELF_TEST, "waiting"))
    }

    fn provokes(&self, site: SiteId) -> bool {
        has(ABORT, site.as_str())
    }

    fn is_test(&self) -> bool {
        true
    }
}
