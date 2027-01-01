use std::{fmt, io};

use lyracord_api::SiteId;
use lyracord_image::{Function, PointerCoverage};

use crate::cache::Cache;
use crate::jumps::all_ways_in;
use crate::{Locator, Place, Places, Resolution, Search, Subject, Unresolved};

/// The answer for one site, or for one of the things that sites share.
#[derive(Clone, Debug)]
pub struct Site<I = SiteId> {
    id: I,
    resolution: Resolution,
    failed_anchor: Option<String>,
    places: Places,
}

impl<I: Subject> Site<I> {
    fn new(id: I, found: Result<Places, Unresolved>) -> Self {
        match found {
            Ok(places) => Self {
                id,
                resolution: Resolution::Ready,
                failed_anchor: None,
                places,
            },
            Err(Unresolved { resolution, anchor }) => Self {
                id,
                resolution,
                failed_anchor: anchor,
                places: Places::default(),
            },
        }
    }

    pub fn id(&self) -> I {
        self.id
    }

    pub fn resolution(&self) -> &Resolution {
        &self.resolution
    }

    /// The anchor that was `Missing` or `Ambiguous`.
    pub fn failed_anchor(&self) -> Option<&str> {
        self.failed_anchor.as_deref()
    }

    /// What was found; empty unless the site is `Ready`.
    pub fn places(&self) -> &Places {
        &self.places
    }
}

/// The resolution, and the anchor where the resolution does not hold it.
impl<I> fmt::Display for Site<I> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{:?}", self.resolution)?;
        match (&self.resolution, &self.failed_anchor) {
            (Resolution::Ambiguous { .. }, Some(anchor)) => write!(formatter, " for {anchor:?}"),
            _ => Ok(()),
        }
    }
}

#[derive(Debug)]
pub struct Report<I = SiteId> {
    /// One for each locator, in the same order.
    pub sites: Vec<Site<I>>,
    /// A locator ran, because the cache had no answer for it.
    pub has_searched: bool,
    /// Why the answers could not be kept for the next start. The sites are right all the same.
    pub cache_error: Option<io::Error>,
}

/// Finds every site, or takes the answer from the cache where one is known and still fits the
/// image.
///
/// A program whose list of pointers is incomplete ([`PointerCoverage::AlignedOnly`]) gets no new
/// answer: a second candidate, or a jump into a function, could be behind a pointer that is not
/// listed. Its sites are `Incompatible` unless the cache knows them from an image that was complete.
pub fn resolve<I: Subject>(
    search: &Search<'_>,
    locators: &[Locator<I>],
    cache: Option<&Cache>,
) -> Report<I> {
    let known = cache.map(|cache| cache.load::<I>(search.image()));
    let mut answers: Vec<_> = locators
        .iter()
        .map(|locator| {
            let kept = known
                .as_ref()
                .and_then(|known| known.answer(locator, search.image()));
            Answer {
                is_new: kept.is_none(),
                found: kept.unwrap_or_else(|| locate(search, locator)),
            }
        })
        .collect();
    refuse_unsafe_hooks(search, &mut answers);
    // What an incomplete image does not show may be in a complete one.
    let is_complete = search.coverage == PointerCoverage::Complete;
    let keep = locators.iter().zip(&answers).filter(|(locator, answer)| {
        let is_failure = I::KEEPS_FAILURES && is_complete && locator.locate().is_some();
        answer.found.is_ok() || is_failure
    });
    let is_news = keep.clone().any(|(_, answer)| answer.is_new);
    let cache_error = cache.filter(|_| is_news).and_then(|cache| {
        let keep = keep.map(|(locator, answer)| (locator, &answer.found));
        cache.save(search.image(), keep).err()
    });
    let mut searched = locators.iter().zip(&answers);
    Report {
        has_searched: searched.any(|(locator, answer)| answer.is_new && locator.locate().is_some()),
        sites: locators
            .iter()
            .zip(answers)
            .map(|(locator, answer)| Site::new(locator.site(), answer.found))
            .collect(),
        cache_error,
    }
}

struct Answer {
    found: Result<Places, Unresolved>,
    /// Not from the cache.
    is_new: bool,
}

fn locate<I: Subject>(search: &Search<'_>, locator: &Locator<I>) -> Result<Places, Unresolved> {
    let locate = locator
        .locate()
        .ok_or_else(|| Unresolved::missing("not implemented"))?;
    if search.coverage == PointerCoverage::AlignedOnly {
        return Err(Unresolved::incompatible(
            "the program's file is gone or was replaced, so its pointers are not all known",
        ));
    }
    let places = locate(search)?;
    places.check(search)?;
    Ok(places)
}

/// Searches the image once for ways into all functions that new answers want to hook.
fn refuse_unsafe_hooks(search: &Search<'_>, answers: &mut [Answer]) {
    let functions: Vec<_> = answers
        .iter()
        .filter(|answer| answer.is_new)
        .filter_map(|answer| answer.found.as_ref().ok())
        .flat_map(hooks)
        .map(|(_, function)| function)
        .collect();
    let mut ways = all_ways_in(search, &functions).into_iter();
    for answer in answers.iter_mut().filter(|answer| answer.is_new) {
        let Ok(places) = &answer.found else { continue };
        let mut refused = None;
        for ((name, function), ways) in hooks(places).zip(&mut ways) {
            if !ways.is_understood {
                refused = Some(format!("targets of the computed jumps in `{name}`"));
            } else if ways.addresses == [function.start] {
                refused = Some(format!(
                    "entry of `{name}` that the function itself never returns to"
                ));
            } else if !ways.addresses.is_empty() {
                refused = Some(format!(
                    "entry of `{name}` without a jump into it from outside"
                ));
            }
        }
        if let Some(anchor) = refused {
            answer.found = Err(Unresolved::missing(&anchor));
        }
    }
}

fn hooks(places: &Places) -> impl Iterator<Item = (&str, Function)> {
    places.iter().filter_map(|(name, place)| match place {
        Place::Hook(function) => Some((name, function)),
        Place::Call(_) | Place::Data(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use lyracord_image::Image;

    use super::*;

    const LOCATORS: [Locator; 2] = [
        Locator::new(SiteId::Typing, 1, |search| {
            Ok(Places::default().call("first", search.image().functions()[0]))
        }),
        Locator::not_implemented(SiteId::Ui),
    ];

    /// Only a running macOS program without its file is read like this, so the test says it.
    #[test]
    fn an_incomplete_list_of_pointers_gives_no_new_answer() {
        let program = std::env::current_exe().expect("this program has a file");
        let image = Image::open(program).expect("this program is a valid image");
        let folder = tempfile::tempdir().expect("a folder");
        let cache = Cache::new(folder.path());
        let mut incomplete = Search::new(&image);
        incomplete.coverage = PointerCoverage::AlignedOnly;
        let report = resolve(&incomplete, &LOCATORS, Some(&cache));
        assert!(matches!(
            report.sites[0].resolution,
            Resolution::Incompatible { .. }
        ));
        assert!(matches!(
            report.sites[1].resolution,
            Resolution::Missing { .. }
        ));

        resolve(&Search::new(&image), &LOCATORS, Some(&cache));
        let report = resolve(&incomplete, &LOCATORS, Some(&cache));
        assert_eq!(
            report.sites[0].resolution == Resolution::Ready,
            image.build_id().is_some(),
            "the answer from the complete image"
        );
    }
}
