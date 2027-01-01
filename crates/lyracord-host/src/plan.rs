//! What this start does with each site and with what sites share, and why.

use std::io;
use std::num::NonZeroUsize;
use std::time::{Duration, Instant};

use lyracord_api::SiteId;
use lyracord_image::Image;
use lyracord_locate::{Cache, Locator, Resolution, Search, SharedId, Site, Subject, resolve};
use serde::Serialize;

use crate::boot::Options;
use crate::contain::contain;
use crate::marker::{self, Verdict};
use crate::probe::Point;
use crate::{HostSite, Located, Refusal, runtime};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum State {
    /// Hooked.
    Active,
    /// Found, but this version of Lyracord does nothing there.
    Inactive,
    Missing,
    Ambiguous,
    Incompatible,
    /// Found, but the hook engine does not accept the function.
    Refused,
    /// Left out on purpose, because of an earlier crash or because hooks are not safe now.
    Off,
}

#[derive(Clone, Debug)]
pub(crate) struct Entry<I = SiteId> {
    pub site: I,
    pub state: State,
    pub reason: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Plan {
    /// One for each site.
    pub entries: Vec<Entry>,
    /// One for each thing that sites share.
    pub shared: Vec<Entry<SharedId>>,
    /// The cache did not have every answer, so the client had to wait for a search.
    pub has_searched: Searched,
    pub build_id: Option<String>,
    pub image_time: Duration,
    pub search_time: Duration,
    pub install_time: Duration,
}

#[derive(Clone, Copy, Debug, Default, Serialize)]
pub(crate) struct Searched {
    sites: bool,
    shared: bool,
}

/// What to do with a site once the image is gone.
enum Next {
    Skip(State, Option<String>),
    Install(Located),
}

impl Plan {
    /// Every site is off for the same reason.
    pub fn without_hooks(options: &Options, reason: &str) -> Self {
        fn off<I>(site: I, reason: &str) -> Entry<I> {
            Entry {
                site,
                state: State::Off,
                reason: Some(reason.to_owned()),
            }
        }
        let sites = options.sites.iter().map(|site| off(site.id(), reason));
        let shared = options.shared.iter().map(|one| off(one.site(), reason));
        Self {
            entries: sites.collect(),
            shared: shared.collect(),
            ..Self::default()
        }
    }

    /// Finds the sites and installs them.
    ///
    /// # Safety
    /// Only in the constructor of the library, while no other thread exists.
    pub unsafe fn carry_out(options: &Options, cache: &Cache, verdict: &Verdict) -> Self {
        let started = Instant::now();
        // SAFETY: nothing else runs, and the image is dropped before the first hook is installed.
        let image = match unsafe { Image::current_process() } {
            Ok(image) => image,
            Err(error) => {
                let reason = format!("the client's code cannot be read: {error}");
                return Self::without_hooks(options, &reason);
            }
        };
        let image_time = started.elapsed();
        let Some(Found {
            sites: next,
            shared,
            has_searched,
        }) = contain(|| find(options, &image, cache, verdict))
        else {
            return Self::without_hooks(options, "Lyracord's search for the sites failed");
        };
        let build_id = image
            .build_id()
            .map(|id| id.iter().map(|byte| format!("{byte:02x}")).collect());
        drop(image);
        let search_time = started.elapsed() - image_time;
        options.probe.reach(Point::Resolved);
        // First, because the sites may need it.
        let shared = shared
            .into_iter()
            // SAFETY: this is the constructor, and no other thread exists.
            .map(|(id, next)| unsafe { take_into_use(id, next) })
            .collect();
        let entries = options
            .sites
            .iter()
            .zip(next)
            .map(|(site, next)| {
                let (state, reason) = put_in_place(options, site, next);
                Entry {
                    site: site.id(),
                    state,
                    reason,
                }
            })
            .collect();
        options.probe.reach(Point::Installed);
        Self {
            entries,
            shared,
            has_searched,
            build_id,
            image_time,
            search_time,
            install_time: started.elapsed() - image_time - search_time,
        }
    }
}

struct Found {
    /// In the order of the options.
    sites: Vec<Next>,
    shared: Vec<(SharedId, Next)>,
    has_searched: Searched,
}

fn find(options: &Options, image: &Image, cache: &Cache, verdict: &Verdict) -> Found {
    // One thread: this one. The launcher has filled the cache on several before the client started,
    // so a search happens here only when that failed.
    let search = Search::with_threads(image, NonZeroUsize::MIN);
    let wanted: Vec<Locator> = options
        .locators
        .iter()
        .filter(|locator| !options.probe.is_missing(locator.site()))
        .copied()
        .collect();
    // Without the kept answers the next start searches again; nothing else is lost.
    let found = resolve(&search, &wanted, Some(cache));
    let shared = resolve(&search, options.shared, Some(cache));
    let has_searched = Searched {
        sites: found.has_searched,
        shared: shared.has_searched,
    };
    let found = found.sites;
    let sites = options.sites.iter().map(|site| {
        if verdict.off.contains(&site.id()) {
            let reason = "Discord crashed while this site was being started; \
                              it is off until the next version or `lyracord launch --normal`";
            return Next::Skip(State::Off, Some(reason.to_owned()));
        }
        let Some(found) = found.iter().find(|found| found.id() == site.id()) else {
            return Next::Skip(State::Missing, Some("no locator".to_owned()));
        };
        if *found.resolution() == Resolution::Ready && site.install().is_none() {
            return Next::Skip(State::Inactive, None);
        }
        next(image, found)
    });
    let sites = sites.collect();
    let shared = shared.sites.iter().map(|found| {
        let next = if options.probe.is_shared_missing(found.id()) {
            Next::Skip(State::Missing, Some("left out by a test".to_owned()))
        } else {
            next(image, found)
        };
        (found.id(), next)
    });
    Found {
        sites,
        shared: shared.collect(),
        has_searched,
    }
}

fn next<I: Subject>(image: &Image, found: &Site<I>) -> Next {
    match found.resolution() {
        Resolution::Ready => match Located::new(image, found) {
            Some(located) => Next::Install(located),
            None => {
                let reason = "a place is not in memory".to_owned();
                Next::Skip(State::Incompatible, Some(reason))
            }
        },
        Resolution::Missing { anchor } => Next::Skip(State::Missing, Some(anchor.clone())),
        Resolution::Ambiguous { .. } => {
            let anchor = found.failed_anchor().map(str::to_owned);
            Next::Skip(State::Ambiguous, anchor)
        }
        Resolution::Incompatible { reason } => {
            Next::Skip(State::Incompatible, Some(reason.clone()))
        }
    }
}

/// The marker does not name what is shared: a crash here counts as one without a named site, and the second
/// of those leads to a start without any hooks.
///
/// # Safety
/// As for [`Plan::carry_out`].
unsafe fn take_into_use(id: SharedId, next: Next) -> Entry<SharedId> {
    let (state, reason) = match next {
        Next::Skip(state, reason) => (state, reason),
        // SAFETY: passed on.
        Next::Install(located) => match contain(|| unsafe { runtime::install(id, &located) }) {
            Some(Ok(())) => (State::Active, None),
            Some(Err(refusal)) => (State::Refused, Some(refusal.to_string())),
            None => (State::Refused, Some(Refusal::Failed.to_string())),
        },
    };
    Entry {
        site: id,
        state,
        reason,
    }
}

fn put_in_place(options: &Options, site: &HostSite, next: Next) -> (State, Option<String>) {
    let id = site.id();
    let install = match next {
        Next::Install(located) => site.install().map(|install| (install, located)),
        Next::Skip(State::Off, reason) => return (State::Off, reason),
        Next::Skip(state, reason) if !options.probe.provokes(id) => return (state, reason),
        Next::Skip(..) => None,
    };
    match named(options, id, || {
        install.map_or(Ok(false), |(install, located)| {
            install(&located).map(|()| true)
        })
    }) {
        Ok(Ok(true)) => (State::Active, None),
        Ok(Ok(false)) => (State::Inactive, None),
        Ok(Err(refusal)) => (State::Refused, Some(refusal.to_string())),
        Err(error) => {
            let reason = format!(
                "the marker for the recovery cannot be written: {}",
                error.kind()
            );
            (State::Off, Some(reason))
        }
    }
}

/// Runs a step while the marker names the site.
fn named(
    options: &Options,
    site: SiteId,
    install: impl FnOnce() -> Result<bool, Refusal>,
) -> io::Result<Result<bool, Refusal>> {
    marker::name(site)?;
    options.probe.reach(Point::Installing(site));
    let result = contain(install).unwrap_or(Err(Refusal::Failed));
    // If this fails, a later crash is blamed on this site: one too many is off then, never one too few.
    drop(marker::unname(site));
    Ok(result)
}
