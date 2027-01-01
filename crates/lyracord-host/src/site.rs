//! What a site consists of on the side of the client.

use std::collections::BTreeMap;

use lyracord_api::SiteId;
use lyracord_hook::{Function, Hook, HookError, OutsideJumps, Target};
use lyracord_image::Image;
use lyracord_locate::{Place, Site, Subject};
use thiserror::Error;

use crate::Gate;

/// The code of one site. Each site has a module of its own in `sites` with a constant of this type.
///
/// To put a site to work, give it an install function that hooks what the site's locator found, and
/// send every call of the detour through the gate:
///
/// ```
/// # #![allow(unsafe_code)]
/// use std::sync::OnceLock;
///
/// use lyracord_api::SiteId;
/// use lyracord_hook::Hook;
/// use lyracord_host::{HostSite, Located, Refusal, Step};
///
/// pub static SITE: HostSite = HostSite::new(SiteId::Typing, install);
///
/// type Notify = extern "C" fn(u64) -> u64;
/// static NOTIFY: OnceLock<Hook<Notify>> = OnceLock::new();
///
/// extern "C" fn notify(channel: u64) -> u64 {
///     let Some(hook) = NOTIFY.get() else { return 0 };
///     SITE.gate().pass(channel, |channel| Step::Continue(channel), |channel| (hook.original())(channel))
/// }
///
/// fn install(located: &Located) -> Result<(), Refusal> {
///     // SAFETY: (here goes how the signature was proven on the pinned build)
///     let hook = unsafe { located.hook("notify", notify as Notify) }?;
///     NOTIFY.set(hook).map_err(|_| Refusal::Twice)
/// }
/// ```
///
/// `install` runs in the constructor, before the client's own code and before any other thread. When it
/// hooks several functions and one is refused, it removes the others before it returns the error.
#[derive(Debug)]
pub struct HostSite {
    id: SiteId,
    install: Option<Install>,
    gate: Gate,
}

type Install = fn(&Located) -> Result<(), Refusal>;

impl HostSite {
    pub const fn new(id: SiteId, install: Install) -> Self {
        Self {
            id,
            install: Some(install),
            gate: Gate::new(id),
        }
    }

    /// A site without code of Lyracord. It is never hooked, even when its locator finds it.
    pub const fn inactive(id: SiteId) -> Self {
        Self {
            id,
            install: None,
            gate: Gate::new(id),
        }
    }

    pub fn id(&self) -> SiteId {
        self.id
    }

    pub fn gate(&self) -> &Gate {
        &self.gate
    }

    pub(crate) fn install(&self) -> Option<Install> {
        self.install
    }
}

/// Why a site that was found is not hooked.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum Refusal {
    #[error("the locator gives no function {0:?}")]
    NoFunction(&'static str),
    #[error(transparent)]
    Hook(#[from] HookError),
    #[error("the site was installed twice")]
    Twice,
    #[error("Lyracord's code for this site failed")]
    Failed,
    /// Found, but it did something else than it should when it was tried out.
    #[error("{0} does not work as expected")]
    Unproven(&'static str),
}

/// The places of a ready site as addresses in this process, so that they outlive the image.
#[derive(Debug)]
pub struct Located {
    /// Address, and the length of a function to hook.
    places: BTreeMap<String, (usize, Option<usize>)>,
}

impl Located {
    /// `None` when a place is not in memory.
    pub(crate) fn new<I: Subject>(image: &Image, site: &Site<I>) -> Option<Self> {
        let places = site.places().iter().map(|(name, place)| {
            let (start, length) = match place {
                Place::Hook(function) => {
                    let length = function.end.0.checked_sub(function.start.0)?;
                    (function.start, Some(usize::try_from(length).ok()?))
                }
                Place::Call(function) => (function.start, None),
                Place::Data(address) => (address, None),
            };
            let address = usize::try_from(image.memory_address(start)?.0).ok()?;
            Some((name.to_owned(), (address, length)))
        });
        Some(Self {
            places: places.collect::<Option<_>>()?,
        })
    }

    /// The address of a place of any kind, such as a function to call.
    pub fn address(&self, name: &str) -> Option<usize> {
        self.places.get(name).map(|(address, _)| *address)
    }

    /// Hooks a function that the locator returned with `Places::hook`.
    ///
    /// # Errors
    /// When there is no such function, or the hook engine refuses it. Nothing is changed then, with the
    /// exceptions at [`Hook::install`].
    ///
    /// # Safety
    /// Only from a site's install function, or from `runtime`. `F` is what the function really takes and
    /// returns, proven on the pinned build, and `detour` does nothing outside the gate of its site; one of
    /// `runtime` contains its own code and stops every unwind of the original.
    pub unsafe fn hook<F: Function>(
        &self,
        name: &'static str,
        detour: F,
    ) -> Result<Hook<F>, Refusal> {
        let Some((address, Some(length))) = self.places.get(name) else {
            return Err(Refusal::NoFunction(name));
        };
        // SAFETY: the locator found a whole function there; the caller vouches for its signature. The
        // framework makes a site ready only when no code in the client's file leads into it from outside.
        // What a file cannot show is listed at `lyracord_locate::outside_jumps`.
        let target = unsafe {
            Target::new(
                F::from_address(*address),
                *length,
                OutsideJumps::searched(&[]),
            )
        };
        // SAFETY: an install function runs in the library's constructor, where no other thread exists.
        // The gate stops every unwind. The client and this library are never unloaded.
        Ok(unsafe { Hook::install(target, detour) }?)
    }
}
