use std::cell::{Cell, RefCell};

use lyracord_api::SiteId;
use lyracord_image::{Address, Function, Image};
use lyracord_locate::{
    Locator, Places, Resolution, Search, Site, absolute_addresses, is_never_called, outside_jumps,
    resolve,
};

use crate::each;
use crate::support::{Fixture, Variant};

/// Each item of the rule that `outside_jumps` documents, its functions in the fixture, and the offsets
/// that are listed for them on x86_64 and on arm64.
type Item = (
    &'static str,
    &'static [(&'static str, &'static [u64], &'static [u64])],
);

const RULE: &[Item] = &[
    (
        "from outside, by name",
        &[
            ("split", &[8], &[8]),
            ("split_marked", &[], &[]),
            ("marked_loop", &[4], &[4]),
            ("called_inside", &[1], &[4]),
            ("edge", &[8], &[8]),
            ("behind_edge", &[], &[]),
            ("short", &[], &[]),
            ("clean", &[], &[]),
            ("uses_clean", &[], &[]),
            ("uses_insides", &[], &[]),
        ],
    ),
    (
        "an address that code takes or the loader fills in",
        &[
            ("addressed", &[1], &[4]),
            ("pointed", &[1], &[4]),
            ("names_itself", &[0], &[0]),
            ("recurses", &[], &[]),
            ("sends", &[], &[]),
        ],
    ),
    (
        "a table that counts from its own start",
        &[
            ("table", &[7], &[8]),
            ("table_marked", &[], &[]),
            ("long_table", &[1], &[4]),
            ("data_table", &[1], &[4]),
            ("entry_table", &[0], &[0]),
            ("dispatched", &[], &[]),
            ("dispatches", &[], &[]),
        ],
    ),
    (
        "a table that counts from an address in the function",
        &[
            ("base_to_entry", &[0], &[0]),
            ("base_to_inside", &[1], &[4]),
            ("base_to_rest", &[], &[]),
            ("marked_entry", &[0], &[0]),
            ("middle_of_table", &[0], &[0]),
            ("middle_given_away", &[0, 4], &[0, 4]),
            // On arm64 words of the next table look like entries too.
            ("mark_given_away", &[4], &[0, 4, 8]),
        ],
    ),
    (
        "a table with an entry whose address other code uses",
        &[
            ("checked_index", &[], &[]),
            ("checked_too_far", &[0], &[0]),
            ("checked_low_half", &[0], &[0]),
            ("checked_with_sign", &[0], &[0]),
            ("checked_on_one_path", &[0], &[0]),
            ("checked_before_change", &[0], &[0]),
            ("checked_before_copy", &[0], &[0]),
            ("checked_other", &[0], &[0]),
            ("checked_without_branch", &[0], &[0]),
            ("unchecked_index", &[0], &[0]),
            ("first_switch", &[], &[]),
        ],
    ),
    (
        "a table of whole addresses",
        &[
            ("pointer_table", &[0], &[0]),
            ("labels_from_one", &[0], &[0]),
            ("labels_second", &[0], &[0]),
            ("labels_first", &[0], &[0]),
            ("place_by_difference", &[0], &[0]),
        ],
    ),
    (
        "another piece of the function",
        &[
            ("loops_to_entry", &[0], &[0]),
            ("cold_by_table", &[0], &[0]),
            ("cold_with_table", &[0], &[0]),
            ("cold_behind_cold", &[0], &[0]),
            ("cold_named", &[0], &[0]),
            ("cold_by_table_named", &[0], &[0]),
        ],
    ),
    (
        "a computed jump that is not understood",
        &[
            ("unknown_base", &[0], &[0]),
            ("foreign_base", &[0], &[0]),
            ("distances_apart", &[0], &[0]),
            ("distances_from_one", &[0], &[0]),
            ("without_sign", &[0], &[0]),
            ("calculated", &[0], &[0]),
            ("saved_target", &[0], &[0]),
            ("shared_end", &[0], &[0]),
            ("wrong_unit", &[0], &[0]),
            ("table_into_other", &[0], &[0]),
            ("behind_a_jump", &[0], &[0]),
            ("unknown_instruction", &[0], &[0]),
            ("table_of_others", &[0], &[0]),
            ("unreached_jump", &[0], &[0]),
            ("jumps_between", &[0], &[0]),
            ("jumps_outside", &[0], &[0]),
        ],
    ),
    (
        "a pointer from outside, and what is none",
        &[
            ("calls_back", &[], &[]),
            ("calls_method", &[], &[]),
            ("calls_boxed", &[], &[]),
            ("calls_import", &[], &[]),
            ("calls_result", &[0], &[0]),
            ("calls_saved", &[0], &[0]),
            ("calls_moved", &[0], &[0]),
            ("calls_either", &[0], &[0]),
            ("calls_back_with_label", &[0], &[0]),
            ("keeps_target", &[0], &[0]),
            ("labels_in_object", &[0], &[0]),
        ],
    ),
    (
        "an address that the code forms for its jump",
        &[("jumps_to_label", &[], &[])],
    ),
    (
        "left to the hook engine: by name inside the function",
        &[("loops_inside", &[], &[])],
    ),
];

#[test]
fn finds_every_way_into_the_first_bytes() {
    let wrong = RefCell::new(Vec::new());
    each(|variant, fixture, image| {
        let search = Search::new(image);
        for (item, functions) in RULE {
            for (name, x86_64, arm64) in *functions {
                let function = image.function_at(fixture.address(name)).expect(name);
                let expected = match variant {
                    Variant::ElfRela | Variant::ElfRelr => x86_64,
                    Variant::MachoChained | Variant::MachoRebase => arm64,
                };
                let expected: Vec<_> = expected
                    .iter()
                    .map(|offset| Address(function.start.0 + offset))
                    .collect();
                let found = outside_jumps(&search, function);
                if found != expected {
                    wrong.borrow_mut().push(format!(
                        "{variant:?}, {item}: {name}: {found:?} instead of {expected:?}"
                    ));
                }
            }
        }
    });
    let wrong = wrong.into_inner();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Resolves a site that hooks the first function with ways in that `wanted` accepts.
fn hooked(image: &Image, wanted: fn(&Function, &[Address]) -> bool) -> Site {
    thread_local! {
        static HOOK: Cell<Option<Function>> = const { Cell::new(None) };
    }
    let search = Search::new(image);
    let mut functions = image.functions().iter().copied();
    HOOK.set(functions.find(|function| wanted(function, &outside_jumps(&search, *function))));
    let locator = Locator::new(SiteId::Typing, 1, |_| {
        Ok(Places::default().hook("typing", HOOK.get().expect("one in the fixture")))
    });
    resolve(&search, &[locator], None).sites.remove(0)
}

/// Resolves a site that hooks these functions of the fixture, each under its own name.
fn hooked_by_name(fixture: &Fixture, search: &Search<'_>, names: &[&'static str]) -> Site {
    thread_local! {
        static HOOKS: RefCell<Vec<(&'static str, Function)>> = const { RefCell::new(Vec::new()) };
    }
    HOOKS.replace(
        names
            .iter()
            .map(|name| {
                (
                    *name,
                    search
                        .image()
                        .function_at(fixture.address(name))
                        .expect(name),
                )
            })
            .collect(),
    );
    let locator = Locator::new(SiteId::Typing, 1, |_| {
        Ok(HOOKS.with_borrow(|hooks| {
            hooks
                .iter()
                .fold(Places::default(), |places, (name, function)| {
                    places.hook(name, *function)
                })
        }))
    });
    resolve(search, &[locator], None).sites.remove(0)
}

#[test]
fn a_function_with_an_outside_jump_is_never_ready() {
    each(|_, _, image| {
        let site = hooked(image, |function, ways| {
            ways.iter().any(|way| *way != function.start)
        });
        let anchor = "entry of `typing` without a jump into it from outside".to_owned();
        assert_eq!(site.resolution(), &Resolution::Missing { anchor });
        assert_eq!(site.places().function("typing"), None);
    });
}

/// A hook would run again in the middle of a call.
#[test]
fn a_function_that_returns_to_its_own_entry_is_never_ready() {
    each(|_, fixture, image| {
        let search = Search::new(image);
        for name in [
            "entry_table",
            "names_itself",
            "loops_to_entry",
            "cold_by_table",
        ] {
            let site = hooked_by_name(fixture, &search, &[name]);
            let anchor = format!("entry of `{name}` that the function itself never returns to");
            assert_eq!(site.resolution(), &Resolution::Missing { anchor });
            assert_eq!(site.places().function(name), None);
        }
    });
}

/// Whether it leads back is not known, which is reason enough.
#[test]
fn a_function_with_a_jump_that_is_not_understood_is_never_ready() {
    each(|_, fixture, image| {
        let search = Search::new(image);
        let site = hooked_by_name(fixture, &search, &["unknown_base"]);
        let anchor = "targets of the computed jumps in `unknown_base`".to_owned();
        assert_eq!(site.resolution(), &Resolution::Missing { anchor });
    });
}

/// Small tables that count from behind the first bytes do no harm, and a table is found although the
/// index does not see its address.
#[test]
fn forms_that_only_arm64_has() {
    each(|variant, fixture, image| {
        if matches!(variant, Variant::MachoChained | Variant::MachoRebase) {
            let search = Search::new(image);
            for (name, ways) in [
                ("byte_table", &[][..]),
                ("far_halves", &[0]),
                ("byte_to_piece", &[0]),
                ("place_by_product", &[0]),
                ("place_by_entry", &[0]),
                ("checked_bytes", &[]),
                ("unchecked_bytes", &[0]),
            ] {
                let function = image.function_at(fixture.address(name)).expect(name);
                let ways: Vec<_> = ways
                    .iter()
                    .map(|offset| Address(function.start.0 + offset))
                    .collect();
                assert_eq!(outside_jumps(&search, function), ways, "{name}");
            }
        }
    });
}

#[test]
fn every_hook_of_a_site_is_searched() {
    each(|_, fixture, image| {
        let search = Search::new(image);
        // In the order of the names, the safe one comes first, then last.
        for (names, expected) in [
            (&["clean", "split"][..], "split"),
            (&["pointed", "recurses"], "pointed"),
        ] {
            let site = hooked_by_name(fixture, &search, names);
            let anchor = format!("entry of `{expected}` without a jump into it from outside");
            assert_eq!(site.resolution(), &Resolution::Missing { anchor });
            assert_eq!(site.places().iter().count(), 0);
        }
        let safe = hooked_by_name(fixture, &search, &["clean", "recurses"]);
        assert_eq!(safe.resolution(), &Resolution::Ready);
    });
}

/// Several sites share one pass over the image. Each has to get its own answer.
#[test]
fn sites_that_are_searched_together_keep_their_own_answers() {
    each(|_, fixture, image| {
        thread_local! {
            static HOOKS: Cell<[Option<Function>; 3]> = const { Cell::new([None; 3]) };
        }
        let names = ["clean", "table", "sends"];
        HOOKS.set(names.map(|name| image.function_at(fixture.address(name))));
        let locators = [
            Locator::new(SiteId::Typing, 1, |_| {
                Ok(Places::default().hook("hook", HOOKS.get()[0].unwrap()))
            }),
            Locator::new(SiteId::Telemetry, 1, |_| {
                Ok(Places::default().hook("hook", HOOKS.get()[1].unwrap()))
            }),
            Locator::new(SiteId::Ui, 1, |_| {
                Ok(Places::default().hook("hook", HOOKS.get()[2].unwrap()))
            }),
        ];
        let sites = resolve(&Search::new(image), &locators, None).sites;
        let ready = |site: &Site| *site.resolution() == Resolution::Ready;
        assert_eq!(
            sites.iter().map(ready).collect::<Vec<_>>(),
            [true, false, true]
        );
    });
}

#[test]
fn tells_a_cold_part_from_a_function_that_is_called() {
    each(|_, fixture, image| {
        let search = Search::new(image);
        let by_jumps = |name: &str| {
            let function = image.function_at(fixture.address(name)).expect(name);
            is_never_called(&search, function)
        };
        assert!(by_jumps("split_cold"));
        assert!(by_jumps("marked_loop_cold"));
        assert!(!by_jumps("clean"), "called by name");
        assert!(!by_jumps("table"), "in a list of pointers");
    });
}

#[test]
fn a_file_has_no_absolute_addresses() {
    each(|_, fixture, image| {
        assert_eq!(absolute_addresses(image, &[fixture.address("split")]), None);
        assert_eq!(
            absolute_addresses(image, &[]),
            None,
            "looks like a clean search"
        );
    });
}
