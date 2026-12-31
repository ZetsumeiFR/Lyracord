//! What the framework costs on the two real programs. They are not in the repository:
//! `LYRACORD_TEST_ELF` and `LYRACORD_TEST_MACHO` name them. A test without its variable prints
//! SKIPPED and fails, so that it never counts as passed.
//!
//! `cargo test -p lyracord-locate --release --test real_binary -- --ignored --nocapture --test-threads=1`

use std::num::NonZeroUsize;
use std::time::Instant;

use lyracord_api::SiteId;
use lyracord_image::Image;
use lyracord_locate::{
    Cache, Locator, Places, Resolution, Search, Unresolved, exactly_one, outside_jumps, resolve,
};

/// Eight locators of the usual kind: a panic location, the functions that use it, their callers,
/// and a function to hook. Each starts in another part of the code. None means anything.
const LOCATORS: [Locator; 8] = [
    Locator::new(SiteId::MessageSend, 1, locate::<0>),
    Locator::new(SiteId::UploadName, 1, locate::<1>),
    Locator::new(SiteId::Typing, 1, locate::<2>),
    Locator::new(SiteId::Telemetry, 1, locate::<3>),
    Locator::new(SiteId::Ui, 1, locate::<4>),
    Locator::new(SiteId::Palette, 1, locate::<5>),
    Locator::new(SiteId::ImageViewer, 1, locate::<6>),
    Locator::new(SiteId::CodeBlock, 1, locate::<7>),
];

fn locate<const PART: usize>(search: &Search<'_>) -> Result<Places, Unresolved> {
    let (image, index) = (search.image(), search.index());
    let panics = index.panic_references("library/core/src/str/mod.rs", 5);
    let users = panics
        .iter()
        .filter_map(|panic| image.function_at(panic.reference.source));
    let callers: usize = users.map(|user| index.calls_to(user.start).len()).sum();
    let all = image.functions();
    let hooked = all[all.len() / 8 * PART..]
        .iter()
        .copied()
        .find(|function| function.end.0 - function.start.0 > 64);
    assert!(callers < usize::MAX);
    Ok(Places::default().hook("hook", exactly_one("any function", hooked)?))
}

fn measure(variable: &str) {
    let Some(path) = std::env::var_os(variable) else {
        panic!("SKIPPED {variable} is not set");
    };
    let start = Instant::now();
    let image = Image::open(path).expect("a valid image");
    println!("{variable}: opened in {:?}", start.elapsed());
    type Start = fn(&Image) -> Search<'_>;
    let starts: [(&str, Start); 2] = [
        ("one thread", |image| {
            Search::with_threads(image, NonZeroUsize::MIN)
        }),
        ("several threads", |image| Search::new(image)),
    ];
    for (threads, start_search) in starts {
        let start = Instant::now();
        let search = start_search(&image);
        search.index();
        println!("{threads}, the index: {:?}", start.elapsed());
        let function = image.functions()[image.functions().len() / 2];
        for round in ["first, with the list of stored parts", "next"] {
            let start = Instant::now();
            outside_jumps(&search, function);
            println!(
                "{threads}, outside jumps of one function, {round}: {:?}",
                start.elapsed()
            );
        }
        let folder = tempfile::tempdir().expect("a folder");
        let cache = Cache::new(folder.path());
        for kind in ["new search, index ready", "from the cache"] {
            let start = Instant::now();
            let report = resolve(&search, &LOCATORS, Some(&cache));
            println!("{threads}, eight sites, {kind}: {:?}", start.elapsed());
            assert!(report.cache_error.is_none());
            for site in report.sites {
                assert_eq!(site.resolution(), &Resolution::Ready);
            }
        }
    }

    let search = Search::new(&image);
    let sample = image
        .functions()
        .iter()
        .step_by(image.functions().len() / 24);
    let sample: Vec<_> = sample.collect();
    let found = sample
        .iter()
        .filter(|function| !outside_jumps(&search, ***function).is_empty());
    println!(
        "{} of {} functions have outside jumps",
        found.count(),
        sample.len()
    );
}

#[test]
#[ignore = "needs LYRACORD_TEST_ELF"]
fn real_binary_elf() {
    measure("LYRACORD_TEST_ELF");
}

#[test]
#[ignore = "needs LYRACORD_TEST_MACHO"]
fn real_binary_macho() {
    measure("LYRACORD_TEST_MACHO");
}
