//! The shared locators on functions with the shapes of the client's, and on the same program with one
//! anchor gone or there twice.

use std::cell::Cell;

use lyracord_image::{Address, Architecture, Image};
use lyracord_locate::{
    Cache, Locator, Place, Resolution, SHARED, Search, SharedId, Site, Subject, Unresolved, resolve,
};

use crate::each;
use crate::support::{Fixture, Variant};

pub fn resolved(image: &Image, id: SharedId) -> Site<SharedId> {
    let locator = SHARED.iter().find(|locator| locator.site() == id);
    let mut report = resolve(&Search::new(image), &[*locator.expect("is listed")], None);
    report.sites.remove(0)
}

/// Files with the older fixups do not name what they import.
pub fn names_imports(variant: Variant) -> bool {
    !matches!(variant, Variant::MachoRebase)
}

fn assert_places(fixture: &Fixture, site: &Site<SharedId>, expected: &[(&str, &str, &str)]) {
    assert_eq!(site.resolution(), &Resolution::Ready, "{site}");
    let found: Vec<_> = site
        .places()
        .iter()
        .map(|(name, place)| match place {
            Place::Hook(function) => (name, "hook", function.start),
            Place::Call(function) => (name, "call", function.start),
            Place::Data(address) => (name, "data", address),
        })
        .collect();
    let expected: Vec<_> = expected
        .iter()
        .map(|(name, kind, symbol)| (*name, *kind, fixture.address(symbol)))
        .collect();
    assert_eq!(found, expected);
}

fn assert_missing(site: &Site<SharedId>, anchor: &str) {
    let anchor = anchor.to_owned();
    assert_eq!(site.resolution(), &Resolution::Missing { anchor });
}

fn assert_ambiguous(site: &Site<SharedId>, anchor: &str) {
    assert_eq!(site.resolution(), &Resolution::Ambiguous { count: 2 });
    assert_eq!(site.failed_anchor(), Some(anchor));
}

/// The program with other bytes at an address.
pub fn changed(fixture: &Fixture, image: &Image, address: Address, bytes: &[u8]) -> Image {
    all_changed(fixture, image, &[(address, bytes)])
}

pub fn all_changed(
    fixture: &Fixture,
    image: &Image,
    changes: &[(Address, impl AsRef<[u8]>)],
) -> Image {
    let mut file = fixture.bytes.clone();
    for (address, bytes) in changes {
        let bytes = bytes.as_ref();
        let offset = image.file_offset(*address).expect("stored in the file");
        let start = usize::try_from(offset.0).unwrap();
        file[start..start + bytes.len()].copy_from_slice(bytes);
    }
    Image::from_bytes(file).expect("still an image")
}

/// The program with another name for a function of the system, of the same length.
fn renamed(fixture: &Fixture, from: &str, to: &str) -> Image {
    let (from, to) = ([from.as_bytes(), b"\0"].concat(), to.as_bytes());
    let mut file = fixture.bytes.clone();
    let places: Vec<_> = file
        .windows(from.len())
        .enumerate()
        .filter(|(_, part)| *part == from)
        .map(|(place, _)| place)
        .collect();
    assert!(!places.is_empty());
    for place in places {
        file[place..place + to.len()].copy_from_slice(to);
    }
    Image::from_bytes(file).expect("still an image")
}

#[test]
fn finds_the_functions_that_everything_uses() {
    each(|variant, fixture, image| {
        let allocator = resolved(image, SharedId::Allocator);
        let interface = resolved(image, SharedId::InterfaceThread);
        if names_imports(variant) {
            let places = [
                ("allocate", "call", "shared_allocate"),
                ("release", "call", "shared_release"),
            ];
            assert_places(fixture, &allocator, &places);
        } else {
            assert_missing(&allocator, "system allocation");
        }
        match (image.architecture(), names_imports(variant)) {
            (Architecture::X86_64, _) => {
                let places = [
                    ("hand-over", "hook", "shared_hand_over"),
                    ("methods", "data", "SHARED_METHODS"),
                    ("post", "call", "shared_for_interface"),
                ];
                assert_places(fixture, &interface, &places);
            }
            (Architecture::Arm64, true) => {
                assert_places(
                    fixture,
                    &interface,
                    &[("post", "call", "shared_for_interface")],
                );
            }
            (Architecture::Arm64, false) => assert!(matches!(
                interface.resolution(),
                Resolution::Incompatible { .. }
            )),
        }
        let places = [
            ("queue-effect", "hook", "shared_queue"),
            ("refresh-windows", "call", "shared_refresh"),
        ];
        assert_places(fixture, &resolved(image, SharedId::Frame), &places);
    });
}

#[test]
fn a_missing_or_doubled_text_is_named() {
    each(|variant, fixture, image| {
        if !names_imports(variant) {
            return;
        }
        for (id, text, other, anchor) in [
            (
                SharedId::InterfaceThread,
                "SHARED_BLOCKING",
                "SHARED_OTHER_BLOCKING",
                "text of the background method",
            ),
            (
                SharedId::Frame,
                "SHARED_REDRAW",
                "SHARED_OTHER_REDRAW",
                "text of the redraw",
            ),
        ] {
            let (text, other) = (fixture.address(text), fixture.address(other));
            let gone = changed(fixture, image, text, b"?");
            assert_missing(&resolved(&gone, id), anchor);
            let first = image.bytes(text, 1).unwrap();
            let doubled = changed(fixture, image, other, first);
            assert_ambiguous(&resolved(&doubled, id), anchor);
        }
    });
}

#[test]
fn a_missing_or_doubled_allocation_is_named() {
    each(|variant, fixture, _| {
        if !names_imports(variant) {
            return;
        }
        let gone = renamed(fixture, "posix_memalign", "posix_memalig_");
        assert_missing(&resolved(&gone, SharedId::Allocator), "system allocation");
        let doubled = renamed(fixture, "getpid", "malloc");
        assert_ambiguous(
            &resolved(&doubled, SharedId::Allocator),
            "system allocation",
        );
        let kept = renamed(fixture, "free", "fre_");
        assert_missing(&resolved(&kept, SharedId::Allocator), "counted release");
    });
}

/// The method behind the one for background work is not what it was.
#[test]
fn another_order_of_the_methods_is_noticed() {
    each(|variant, fixture, image| {
        if !matches!(variant, Variant::ElfRela) {
            return;
        }
        // An entry of the relocations: the slot, the kind and the target.
        let slot = fixture.address("SHARED_NEXT_METHOD").0.to_le_bytes();
        let target = fixture.address("shared_for_interface").0.to_le_bytes();
        let entry = [slot, 8_u64.to_le_bytes(), target].concat();
        let [entry] = image.find(&entry)[..] else {
            panic!("one relocation for the slot");
        };
        for (other, is_missing) in [("SHARED_BLOCKING", true), ("shared_log", false)] {
            let other = fixture.address(other).0.to_le_bytes();
            let other = changed(fixture, image, Address(entry.0 + 16), &other);
            let site = resolved(&other, SharedId::InterfaceThread);
            if is_missing {
                assert_missing(&site, "method for interface work");
            } else {
                let found = site.resolution();
                assert!(matches!(found, Resolution::Incompatible { .. }), "{site}");
            }
        }
    });
}

#[test]
fn names_what_is_shared() {
    assert_eq!(
        SHARED.map(|locator| locator.site().name()),
        ["allocator", "interface-thread", "frame"]
    );
}

thread_local! {
    static SEARCHES: Cell<usize> = const { Cell::new(0) };
}

/// A start must not search for something again that the build does not have.
#[test]
fn what_is_missing_is_searched_once_for_each_build() {
    const LOCATORS: [Locator<SharedId>; 2] = [
        Locator::new(SharedId::Frame, 1, |_| {
            SEARCHES.set(SEARCHES.get() + 1);
            Err(Unresolved::ambiguous("redraw", 3))
        }),
        Locator::not_implemented(SharedId::Allocator),
    ];
    each(|_, _, image| {
        if image.build_id().is_none() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let cache = Cache::new(folder.path());
        let before = SEARCHES.get();
        for round in 0..3 {
            let report = resolve(&Search::new(image), &LOCATORS, Some(&cache));
            assert!(report.cache_error.is_none());
            assert_eq!(report.has_searched, round == 0);
            assert_ambiguous_three(&report.sites[0]);
            assert_missing(&report.sites[1], "not implemented");
        }
        assert_eq!(SEARCHES.get(), before + 1);

        // Another version of the locator, or another build, is a new question.
        let newer = [Locator::new(SharedId::Frame, 2, LOCATE)];
        assert!(resolve(&Search::new(image), &newer, Some(&cache)).has_searched);
    });
}

const LOCATE: fn(&Search<'_>) -> Result<lyracord_locate::Places, Unresolved> =
    |_| Err(Unresolved::missing("redraw"));

fn assert_ambiguous_three(site: &Site<SharedId>) {
    assert_eq!(site.resolution(), &Resolution::Ambiguous { count: 3 });
    assert_eq!(site.failed_anchor(), Some("redraw"));
}

/// Both kinds share the folder, and neither replaces the answers of the other.
#[test]
fn sites_and_shared_answers_are_kept_side_by_side() {
    each(|variant, _, image| {
        if image.build_id().is_none() || !names_imports(variant) {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        let cache = Cache::new(folder.path());
        let sites = [Locator::new(
            lyracord_api::SiteId::Typing,
            1,
            crate::locate_sends,
        )];
        for is_first in [true, false] {
            let search = Search::new(image);
            assert_eq!(
                resolve(&search, &sites, Some(&cache)).has_searched,
                is_first
            );
            let shared = resolve(&search, &SHARED, Some(&cache));
            assert_eq!(shared.has_searched, is_first);
            for site in shared.sites {
                assert_eq!(site.resolution(), &Resolution::Ready);
            }
        }
    });
}
