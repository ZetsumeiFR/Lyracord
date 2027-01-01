use std::collections::BTreeMap;

use lyracord_api::SiteId;
use lyracord_image::{Address, Function};

use crate::{Search, Subject, Unresolved};

/// How one site is found, or one of the things that sites share.
#[derive(Clone, Copy, Debug)]
pub struct Locator<I = SiteId> {
    site: I,
    version: u32,
    locate: Option<Locate>,
}

type Locate = fn(&Search<'_>) -> Result<Places, Unresolved>;

impl<I: Subject> Locator<I> {
    /// `version` belongs to the answers kept in a [`Cache`](crate::Cache). The locators of this crate
    /// need not raise it: a change of the crate's own source already makes the cache search again.
    pub const fn new(site: I, version: u32, locate: Locate) -> Self {
        Self {
            site,
            version,
            locate: Some(locate),
        }
    }

    /// A site that is always `Missing` with the anchor `not implemented`.
    pub const fn not_implemented(site: I) -> Self {
        Self {
            site,
            version: 0,
            locate: None,
        }
    }

    pub const fn site(&self) -> I {
        self.site
    }

    pub(crate) const fn version(&self) -> u32 {
        self.version
    }

    pub(crate) const fn locate(&self) -> Option<Locate> {
        self.locate
    }
}

/// Something a locator found. A function is given whole, as [`Image::function_at`] tells it.
///
/// [`Image::function_at`]: lyracord_image::Image::function_at
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// A function that Lyracord will hook. The framework looks for every way back into its first bytes
    /// but jumps by name inside the function; see [`outside_jumps`](crate::outside_jumps), which is empty
    /// for it. The hook engine checks those and can still refuse the function, so the caller has to
    /// expect that for a `Ready` site.
    Hook(Function),
    /// A function that Lyracord only calls.
    Call(Function),
    /// A constant or a variable.
    Data(Address),
}

impl Place {
    fn start(self) -> Address {
        match self {
            Self::Hook(function) | Self::Call(function) => function.start,
            Self::Data(address) => address,
        }
    }
}

/// What a site consists of, each part under a name of Lyracord's own. A name used twice is a mistake
/// that keeps the site from being `Ready`; several candidates belong into
/// [`exactly_one`](crate::exactly_one).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places {
    places: BTreeMap<String, Place>,
    repeated: Option<String>,
}

impl Places {
    #[must_use]
    pub fn hook(self, name: &str, function: Function) -> Self {
        self.with(name, Place::Hook(function))
    }

    #[must_use]
    pub fn call(self, name: &str, function: Function) -> Self {
        self.with(name, Place::Call(function))
    }

    #[must_use]
    pub fn data(self, name: &str, address: Address) -> Self {
        self.with(name, Place::Data(address))
    }

    pub(crate) fn with(mut self, name: &str, place: Place) -> Self {
        if self.places.insert(name.to_owned(), place).is_some() {
            self.repeated = Some(name.to_owned());
        }
        self
    }

    /// Refuses what no correct locator returns.
    pub(crate) fn check(&self, search: &Search<'_>) -> Result<(), Unresolved> {
        let image = search.image();
        let mistake =
            |what: String| Err(Unresolved::incompatible(format!("wrong locator: {what}")));
        if let Some(name) = &self.repeated {
            return mistake(format!("`{name}` is given twice"));
        }
        if self.places.is_empty() {
            return mistake("it returns no place".to_owned());
        }
        for (name, place) in &self.places {
            match *place {
                Place::Hook(function) | Place::Call(function) => {
                    if image.function_at(function.start) != Some(function) {
                        return mistake(format!("`{name}` is not a whole function"));
                    }
                }
                Place::Data(address) => {
                    if image.function_at(address).is_some() {
                        return mistake(format!("`{name}` is code, not data"));
                    }
                    // A file has no bytes for variables that start as zero, only code that uses them.
                    let is_there = image.memory_address(address).is_some()
                        || image.bytes(address, 1).is_some()
                        || !search.index().references_to(address).is_empty();
                    if !is_there {
                        return mistake(format!("`{name}` is outside the image"));
                    }
                }
            }
        }
        Ok(())
    }

    /// The function to hook under this name.
    pub fn function(&self, name: &str) -> Option<Function> {
        match self.places.get(name)? {
            Place::Hook(function) => Some(*function),
            Place::Call(_) | Place::Data(_) => None,
        }
    }

    /// The address under this name, whatever is there.
    pub fn get(&self, name: &str) -> Option<Address> {
        self.places.get(name).map(|place| place.start())
    }

    /// In the order of the names.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Place)> {
        self.places
            .iter()
            .map(|(name, place)| (name.as_str(), *place))
    }
}
