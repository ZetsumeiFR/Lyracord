//! Finds the places in Phoenix where Lyracord steps in, or says which one is missing.
//!
//! [`resolve`] runs one [`Locator`] per site and gives each site a [`Resolution`]. Only a single
//! candidate for every anchor makes a site `Ready`; the framework never picks one of several.
//!
//! ```no_run
//! # use lyracord_image::Image;
//! # use lyracord_locate::{SITES, Search, resolve};
//! let image = Image::open("discord-phoenix")?;
//! for site in resolve(&Search::new(&image), &SITES, None).sites {
//!     println!("{} {:?}", site.id(), site.resolution());
//! }
//! # Ok::<(), lyracord_image::Error>(())
//! ```
//!
//! # Adding a locator
//!
//! Replace `LOCATOR` in the module of the site. The function gets the image and one index that all
//! sites share, and returns named [`Places`]. [`exactly_one`] ends it with the name of the anchor
//! that failed:
//!
//! ```
//! # use lyracord_api::SiteId;
//! # use lyracord_locate::{Locator, Places, Search, Unresolved, exactly_one};
//! const LOCATOR: Locator = Locator::new(SiteId::Typing, 1, locate);
//!
//! fn locate(search: &Search<'_>) -> Result<Places, Unresolved> {
//!     let image = search.image();
//!     let text = exactly_one("typing text", image.find("some text of the client"))?;
//!     let users = search.index().references_to(text);
//!     let users = users.iter().filter_map(|user| image.function_at(user.source));
//!     Ok(Places::default().hook("typing", exactly_one("function of the typing text", users)?))
//! }
//! ```
//!
//! Names of anchors and places are shown to users and stored in pins: use own words, never a text
//! of the client. After every change of a locator write new pins (see `tests/pins`).
//!
//! # What a locator has to watch
//!
//! A compiler moves rarely used code of a function to another place, and the image lists that cold part
//! as a function of its own. Texts and panic locations are often used there, so
//! [`Image::function_at`](lyracord_image::Image::function_at) of such a use can give the part instead of
//! the function. A part is a whole function to the framework and can be `Ready`, but it is not entered
//! like a function: a hook on it breaks the client. Ask [`is_never_called`] before hooking or calling
//! what was found through its content. When it says yes, go on from the code that jumps into it, with
//! [`Index::references_to`](lyracord_image::Index::references_to), until a function is called or named by a
//! pointer. The unwind data would tell the two apart better, but the image does not offer it.
//!
//! A `Ready` hook has no way in but its entry, as far as the file shows. What the file does not
//! show is listed at [`outside_jumps`].

mod body;
mod cache;
mod code;
mod jumps;
mod limit;
mod locator;
mod resolution;
mod resolve;
mod search;
mod shared;
mod sites;
mod source;
mod subject;
mod trace;

pub use cache::Cache;
pub use jumps::{absolute_addresses, is_never_called, outside_jumps};
pub use locator::{Locator, Place, Places};
pub use resolution::{Resolution, Unresolved, exactly_one};
pub use resolve::{Report, Site, resolve};
pub use search::Search;
pub use shared::SHARED;
pub use sites::SITES;
pub use subject::{SharedId, Subject};
