use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use lyracord_api::SiteId;
use lyracord_image::Image;
use lyracord_locate::{Cache, Locator, Places, Report, Resolution, Search, Unresolved, resolve};

use crate::support::{Fixture, Variant};
use crate::{each, locate_sends};

thread_local! {
    /// How often this test ran its locator.
    static SEARCHES: Cell<usize> = const { Cell::new(0) };
}

fn counted(search: &Search<'_>) -> Result<Places, Unresolved> {
    SEARCHES.set(SEARCHES.get() + 1);
    locate_sends(search)
}

const LOCATORS: [Locator; 1] = [Locator::new(SiteId::MessageSend, 1, counted)];

/// Resolves, checks the answer, and says whether the locator ran.
fn searches(fixture: &Fixture, search: &Search<'_>, locators: &[Locator], folder: &Path) -> bool {
    let before = SEARCHES.get();
    let report = resolve(search, locators, Some(&Cache::new(folder)));
    assert_right(fixture, &report);
    assert!(report.cache_error.is_none(), "{:?}", report.cache_error);
    SEARCHES.get() > before
}

fn assert_right(fixture: &Fixture, report: &Report) {
    let [site] = &report.sites[..] else {
        panic!("one site was asked for");
    };
    assert_eq!(site.resolution(), &Resolution::Ready);
    let function = site.places().function("send").expect("the function");
    assert_eq!(function.start, fixture.address("sends"));
    assert_eq!(
        site.places().get("text"),
        Some(fixture.address("SEND_TEXT"))
    );
}

/// The formats whose fixture has a build id.
fn each_with_id(check: impl Fn(&Fixture, &Search<'_>, &Path)) {
    each(|_, fixture, image| {
        if image.build_id().is_some() {
            check(
                fixture,
                &Search::new(image),
                tempfile::tempdir().expect("a folder").path(),
            );
        }
    });
}

fn results(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).expect("the cache folder");
    entries
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .collect()
}

fn result(folder: &Path) -> PathBuf {
    let mut results = results(folder);
    assert_eq!(results.len(), 1, "{results:?}");
    results.remove(0)
}

#[test]
fn a_second_start_does_not_search() {
    each_with_id(|fixture, search, folder| {
        assert!(searches(fixture, search, &LOCATORS, folder));
        assert!(!searches(fixture, search, &LOCATORS, folder));
    });
}

#[test]
fn a_changed_locator_searches_again() {
    each_with_id(|fixture, search, folder| {
        let newer = [Locator::new(SiteId::MessageSend, 2, counted)];
        searches(fixture, search, &LOCATORS, folder);
        assert!(
            searches(fixture, search, &newer, folder),
            "the older answer was used"
        );
        assert!(!searches(fixture, search, &newer, folder));
    });
}

#[test]
fn an_answer_for_one_site_is_not_used_for_another() {
    each_with_id(|fixture, search, folder| {
        searches(fixture, search, &LOCATORS, folder);
        let path = result(folder);
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace("message-send", "typing")).unwrap();
        let typing = [Locator::new(SiteId::Typing, 1, counted)];
        assert!(searches(fixture, search, &typing, folder));
    });
}

#[test]
fn a_damaged_file_costs_one_search_and_is_replaced() {
    each_with_id(|fixture, search, folder| {
        searches(fixture, search, &LOCATORS, folder);
        let path = result(folder);
        let good = fs::read(&path).unwrap();
        let start = fixture.address("sends").0;
        let text = String::from_utf8(good.clone()).unwrap();
        assert!(text.contains(&start.to_string()), "{text}");
        let other_function =
            text.replace(&start.to_string(), &fixture.address("clean").0.to_string());
        let other_text = text.replace(
            &fixture.address("SEND_TEXT").0.to_string(),
            &(fixture.address("SEND_TEXT").0 + 1).to_string(),
        );
        assert_ne!(other_text, text);
        let other_kind = text.replace("\"kind\":\"hook\"", "\"kind\":\"call\"");
        assert_ne!(other_kind, text);
        let newer_schema = text.replace("\"schema_version\":1", "\"schema_version\":2");
        assert_ne!(newer_schema, text);
        let mut damaged = vec![
            other_function.into_bytes(),
            other_text.into_bytes(),
            other_kind.into_bytes(),
            newer_schema.into_bytes(),
            b"\0\xff not json".to_vec(),
            b"{}".to_vec(),
            b"[[[[".repeat(10_000),
            vec![b' '; 2 << 20],
        ];
        damaged.extend(
            (0..good.len())
                .step_by(7)
                .map(|length| good[..length].to_vec()),
        );
        for bytes in damaged {
            fs::write(&path, &bytes).unwrap();
            let shown = String::from_utf8_lossy(&bytes[..bytes.len().min(400)]);
            assert!(
                searches(fixture, search, &LOCATORS, folder),
                "was used: {shown}"
            );
            assert_eq!(fs::read(&path).unwrap(), good, "was not replaced: {shown}");
        }
    });
}

/// The other build has the same code at the same addresses, so only its id tells them apart.
#[test]
fn a_file_of_another_build_is_not_used() {
    each_with_id(|fixture, search, folder| {
        searches(fixture, search, &LOCATORS, folder);
        let own = result(folder);
        let id = search.image().build_id().unwrap();
        let mut bytes = fixture.bytes.clone();
        let place = bytes.windows(id.len()).position(|part| part == id);
        bytes[place.expect("the id in the file")] ^= 1;
        let other = Image::from_bytes(bytes).expect("still an image");
        assert_ne!(other.build_id(), Some(id));
        let other = Search::new(&other);
        let other_folder = tempfile::tempdir().unwrap();
        searches(fixture, &other, &LOCATORS, other_folder.path());
        fs::copy(result(other_folder.path()), &own).unwrap();
        assert!(searches(fixture, search, &LOCATORS, folder));
    });
}

#[test]
fn an_image_without_a_build_id_is_never_cached() {
    let mut checked = 0;
    for (variant, fixture) in crate::fixtures() {
        if !matches!(variant, Variant::ElfRelr | Variant::MachoRebase) {
            continue;
        }
        let image = fixture.image();
        assert_eq!(image.build_id(), None);
        let search = Search::new(&image);
        let folder = tempfile::tempdir().unwrap();
        assert!(searches(fixture, &search, &LOCATORS, folder.path()));
        assert!(searches(fixture, &search, &LOCATORS, folder.path()));
        assert_eq!(results(folder.path()), [] as [PathBuf; 0]);
        checked += 1;
    }
    assert!(checked > 0);
}

/// The same build id, but other code where the hook would go, as after a patch by another program.
#[test]
fn an_answer_that_no_longer_fits_the_image_is_searched_again() {
    each_with_id(|fixture, search, folder| {
        searches(fixture, search, &LOCATORS, folder);
        let entry = search
            .image()
            .file_offset(fixture.address("sends"))
            .unwrap();
        let mut bytes = fixture.bytes.clone();
        bytes[usize::try_from(entry.0).unwrap()] ^= 1;
        let patched = Image::from_bytes(bytes).expect("still an image");
        assert_eq!(patched.build_id(), search.image().build_id());
        let patched = Search::new(&patched);
        assert!(searches(fixture, &patched, &LOCATORS, folder));
    });
}

#[test]
fn only_ready_sites_are_kept() {
    each_with_id(|_, search, folder| {
        let locators = [
            Locator::new(SiteId::Typing, 1, |_| {
                SEARCHES.set(SEARCHES.get() + 1);
                Err(Unresolved::missing("typing text"))
            }),
            Locator::not_implemented(SiteId::Ui),
        ];
        for round in 1..=2 {
            let before = SEARCHES.get();
            resolve(search, &locators, Some(&Cache::new(folder)));
            assert_eq!(SEARCHES.get(), before + 1, "round {round}");
        }
        assert_eq!(results(folder), [] as [PathBuf; 0]);
    });
}

#[test]
fn an_unusable_folder_is_reported_and_costs_no_answer() {
    each_with_id(|fixture, search, folder| {
        let file = folder.join("a file");
        fs::write(&file, "").unwrap();
        let report = resolve(search, &LOCATORS, Some(&Cache::new(&file)));
        assert_right(fixture, &report);
        assert!(report.cache_error.is_some());

        searches(fixture, search, &LOCATORS, folder);
        let path = result(folder);
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        let report = resolve(search, &LOCATORS, Some(&Cache::new(folder)));
        assert_right(fixture, &report);
        assert!(report.cache_error.is_some());
    });
}
