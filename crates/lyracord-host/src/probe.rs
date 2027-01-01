//! Where a test can step in. The shipped library uses [`NoProbe`].

use lyracord_api::{Plugin, SiteId};
use lyracord_locate::SharedId;

/// Steps of a start, in their order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Point {
    /// In the managed client, before anything was written.
    Entered,
    /// The marker is written.
    Marked,
    /// The sites are resolved and the image is dropped.
    Resolved,
    /// The site is named in the marker and will be installed next.
    Installing(SiteId),
    Installed,
    /// Lyracord's own threads exist.
    Started,
    /// The constructor is done and returns next.
    Left,
    /// The site is named in the marker and will be called for the first time next.
    FirstCall(SiteId),
    /// The plugins are where the settings want them. Reached again after each change.
    Applied,
    /// The engine was busy with an earlier change, so this one is tried again.
    Busy,
    /// `status.json` was written.
    Reported,
    /// The marker says that the client is healthy.
    Healthy,
}

/// Every method does nothing unless a test says otherwise.
pub trait Probe: Sync {
    fn reach(&self, _point: Point) {}

    /// Leaves the site out as if it were not in the client.
    fn is_missing(&self, _site: SiteId) -> bool {
        false
    }

    /// The same for something that sites share.
    fn is_shared_missing(&self, _shared: SharedId) -> bool {
        false
    }

    /// Runs the self-test of `runtime` once the client's interface runs.
    fn tests_runtime(&self) -> bool {
        false
    }

    /// After that test, always leaves some work waiting for the interface thread, so that the client ends with it.
    fn keeps_work_waiting(&self) -> bool {
        false
    }

    /// Goes through the marker and [`Point::Installing`] even for a site that is not ready.
    fn provokes(&self, _site: SiteId) -> bool {
        false
    }

    /// More built-in plugins.
    fn plugins(&self) -> Vec<Box<dyn Plugin>> {
        Vec::new()
    }

    /// Shown in `status.json`: this library has test switches.
    fn is_test(&self) -> bool {
        false
    }
}

pub struct NoProbe;

impl Probe for NoProbe {}
