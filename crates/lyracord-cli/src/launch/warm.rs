//! Finds the sites, and what they share, before the client starts.
//!
//! Inside the client only one thread exists when the hooks are installed, and there the search takes
//! about two seconds. Here it runs on several threads, once for each build of the client and of
//! Lyracord, and leaves its answers in the cache, which the library checks against the running client.

use std::error::Error;
use std::fmt::Write;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use lyracord_core::files;
use lyracord_image::Image;
use lyracord_locate::{Cache, Locator, SHARED, SITES, Search, SharedId, Subject, resolve};
use lyracord_phoenix::Build;

/// Says for what the search was made. The cache's own files decide whether an answer is right.
const STAMP: &str = "searched";

pub fn fill_cache(build: &Build, folder: &Path) -> Result<(), Box<dyn Error>> {
    // The search changes with this program, whose version alone would not tell two builds apart.
    let program = fs::metadata(std::env::current_exe()?)?;
    let mut stamp = String::new();
    writeln!(stamp, "{}", build.package_sha256())?;
    writeln!(stamp, "{} {}", env!("CARGO_PKG_VERSION"), program.len())?;
    writeln!(stamp, "{} {}", program.mtime(), program.mtime_nsec())?;
    // A stamp without this line is from a Lyracord that searched for the sites alone.
    writeln!(stamp, "sites and shared")?;
    fill(
        &build.main_binary(),
        &stamp,
        folder,
        (&SITES, &SHARED),
        || {
            eprintln!(
                "note: Lyracord looks at this new version of Discord. It takes a few seconds and \
                 happens once."
            );
        },
    )
}

/// Searches for both kinds unless the stamp says that it was done. When one search fails, the other still
/// leaves its answers, and there is no stamp, so the next start tries again. `begin` is called before a search.
fn fill(
    client: &Path,
    stamp: &str,
    folder: &Path,
    (sites, shared): (&[Locator], &[Locator<SharedId>]),
    begin: impl FnOnce(),
) -> Result<(), Box<dyn Error>> {
    let path = folder.join(STAMP);
    if files::read(&path, 4096).is_ok_and(|known| known == stamp.as_bytes()) {
        return Ok(());
    }
    begin();
    let image = Image::open(client)?;
    let search = Search::new(&image);
    let cache = Cache::new(folder);
    let searches = [
        search_for(&search, sites, &cache),
        search_for(&search, shared, &cache),
    ];
    searches.into_iter().collect::<Result<(), _>>()?;
    fs::create_dir_all(folder)?;
    files::replace(&path, stamp.as_bytes())?;
    Ok(())
}

fn search_for<I: Subject>(
    search: &Search<'_>,
    locators: &[Locator<I>],
    cache: &Cache,
) -> Result<(), Box<dyn Error>> {
    // The client starts also when a locator has a mistake.
    let report = catch_unwind(AssertUnwindSafe(|| resolve(search, locators, Some(cache))))
        .map_err(|_| "a locator failed")?;
    report.cache_error.map_or(Ok(()), |error| Err(error.into()))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::PathBuf;

    use lyracord_api::SiteId;
    use lyracord_locate::{Places, Resolution, Unresolved};
    use tempfile::TempDir;

    use super::*;

    thread_local! {
        /// How often this test searched for the sites, and for what they share.
        static SEARCHES: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    }

    const FOUND: [Locator; 1] = [Locator::new(SiteId::Typing, 1, |search| {
        let (sites, shared) = SEARCHES.get();
        SEARCHES.set((sites + 1, shared));
        Ok(Places::default().call("first", search.image().functions()[0]))
    })];
    const ABSENT: [Locator<SharedId>; 1] = [Locator::new(SharedId::Frame, 1, |_| {
        let (sites, shared) = SEARCHES.get();
        SEARCHES.set((sites, shared + 1));
        Err(Unresolved::missing("redraw"))
    })];
    const BROKEN: [Locator<SharedId>; 1] =
        [Locator::new(SharedId::Frame, 1, |_| panic!("a mistake"))];

    fn program() -> PathBuf {
        std::env::current_exe().unwrap()
    }

    fn filled(folder: &TempDir, stamp: &str) -> (u32, u32) {
        let before = SEARCHES.get();
        let mut is_told = false;
        let locators = (&FOUND[..], &ABSENT[..]);
        fill(&program(), stamp, folder.path(), locators, || {
            is_told = true;
        })
        .unwrap();
        let after = SEARCHES.get();
        let searches = (after.0 - before.0, after.1 - before.1);
        assert_eq!(is_told, searches != (0, 0), "the user is told of a search");
        searches
    }

    /// What the library does in the constructor of the client.
    fn has_to_search(folder: &TempDir) -> (bool, bool) {
        let image = Image::open(program()).unwrap();
        let (search, cache) = (Search::new(&image), Cache::new(folder.path()));
        let shared = resolve(&search, &ABSENT, Some(&cache));
        let anchor = "redraw".to_owned();
        let missing = Resolution::Missing { anchor };
        assert_eq!(shared.sites[0].resolution(), &missing);
        (
            resolve(&search, &FOUND, Some(&cache)).has_searched,
            shared.has_searched,
        )
    }

    #[test]
    fn a_filled_cache_leaves_nothing_to_search_even_for_what_is_missing() {
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(filled(&folder, "new"), (1, 1));
        assert_eq!(filled(&folder, "new"), (0, 0));
        assert_eq!(has_to_search(&folder), (false, false));
    }

    /// As left by a Lyracord that knew only sites.
    #[test]
    fn an_old_stamp_leads_to_one_new_search() {
        let folder = tempfile::tempdir().unwrap();
        fill(&program(), "old", folder.path(), (&FOUND, &[]), || {}).unwrap();
        assert_eq!(filled(&folder, "new").1, 1);
        assert_eq!(filled(&folder, "new"), (0, 0));
        assert_eq!(has_to_search(&folder), (false, false));
    }

    #[test]
    fn a_search_that_fails_costs_the_other_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let failed = fill(&program(), "new", folder.path(), (&FOUND, &BROKEN), || {});
        assert_eq!(failed.unwrap_err().to_string(), "a locator failed");
        assert!(!folder.path().join(STAMP).exists());
        assert_eq!(filled(&folder, "new"), (0, 1), "the sites were kept");
    }
}
