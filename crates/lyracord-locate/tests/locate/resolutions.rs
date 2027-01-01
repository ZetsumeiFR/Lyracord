use std::cell::Cell;

use lyracord_api::SiteId;
use lyracord_image::{Address, Function};
use lyracord_locate::{
    Locator, Places, Resolution, SITES, Search, Site, Unresolved, exactly_one, resolve,
};

use crate::{each, locate_sends};

fn one(search: &Search<'_>, locate: fn(&Search<'_>) -> Result<Places, Unresolved>) -> Site {
    let locators = [Locator::new(SiteId::MessageSend, 1, locate)];
    let mut report = resolve(search, &locators, None);
    assert!(report.cache_error.is_none());
    assert_eq!(report.sites.len(), 1);
    report.sites.remove(0)
}

/// The sites are a promise to users: no more, no fewer, and none for the client's access check or
/// its expiry.
#[test]
fn declares_exactly_the_eight_sites() {
    assert_eq!(
        SITES.map(|locator| locator.site().as_str()),
        [
            "message-send",
            "upload-name",
            "typing",
            "telemetry",
            "ui",
            "palette",
            "image-viewer",
            "code-block",
        ]
    );
}

#[test]
fn a_site_without_a_locator_is_missing() {
    each(|_, _, image| {
        let report = resolve(&Search::new(image), &SITES, None);
        for (site, id) in report.sites.iter().zip(SiteId::ALL) {
            assert_eq!(site.id(), id);
            let anchor = "not implemented".to_owned();
            assert_eq!(site.resolution(), &Resolution::Missing { anchor });
        }
    });
}

#[test]
fn a_ready_site_names_its_places() {
    each(|_, fixture, image| {
        let site = one(&Search::new(image), locate_sends);
        assert_eq!(site.resolution(), &Resolution::Ready);
        assert_eq!(site.failed_anchor(), None);
        let function = site.places().function("send").expect("a function to hook");
        assert_eq!(function.start, fixture.address("sends"));
        assert_eq!(
            site.places().get("text"),
            Some(fixture.address("SEND_TEXT"))
        );
        assert_eq!(site.places().get("another"), None);
        assert_eq!(site.places().function("text"), None, "is not to be hooked");
    });
}

#[test]
fn a_missing_anchor_is_named() {
    each(|_, _, image| {
        let site = one(&Search::new(image), |search| {
            let found = search.image().find("lyracord fixture: absent.");
            Ok(Places::default().data("text", exactly_one("absent text", found)?))
        });
        let anchor = "absent text".to_owned();
        assert_eq!(site.resolution(), &Resolution::Missing { anchor });
        assert_eq!(site.failed_anchor(), Some("absent text"));
        assert_eq!(site.places().get("text"), None);
    });
}

#[test]
fn several_candidates_are_counted_and_none_is_taken() {
    each(|_, _, image| {
        let site = one(&Search::new(image), |search| {
            let found = search.image().find("lyracord fixture: twice.");
            Ok(Places::default().data("text", exactly_one("twice text", found)?))
        });
        assert_eq!(site.resolution(), &Resolution::Ambiguous { count: 2 });
        assert_eq!(site.failed_anchor(), Some("twice text"));
        assert_eq!(site.places().get("text"), None);
    });
}

#[test]
fn a_locator_can_refuse_what_it_found() {
    each(|_, _, image| {
        let site = one(&Search::new(image), |_| {
            Err(Unresolved::incompatible("takes four arguments, not three"))
        });
        let reason = "takes four arguments, not three".to_owned();
        assert_eq!(site.resolution(), &Resolution::Incompatible { reason });
        assert_eq!(site.failed_anchor(), None);
    });
}

#[test]
fn a_candidate_that_is_found_twice_counts_once() {
    each(|_, fixture, image| {
        let search = Search::new(image);
        let references = search.index().references_to(fixture.address("SEND_TEXT"));
        assert_eq!(references.len(), 2, "in one function");
        assert_eq!(one(&search, locate_sends).resolution(), &Resolution::Ready);
    });
}

/// A mistake in a locator is never Ready, and the reason says what it is.
fn refused(search: &Search<'_>, locate: fn(&Search<'_>) -> Result<Places, Unresolved>) -> String {
    let site = one(search, locate);
    assert_eq!(site.places(), &Places::default());
    match site.resolution() {
        Resolution::Incompatible { reason } => reason.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn only_a_whole_function_can_be_hooked_or_called() {
    each(|_, _, image| {
        let search = Search::new(image);
        fn middle(search: &Search<'_>) -> Function {
            let Function { start, end } = search.image().functions()[1];
            let start = Address(start.0 + 4);
            Function { start, end }
        }
        let hook = refused(&search, |search| {
            Ok(Places::default().hook("send", middle(search)))
        });
        assert!(hook.contains("`send` is not a whole function"), "{hook}");
        let call = refused(&search, |search| {
            Ok(Places::default().call("send", middle(search)))
        });
        assert!(call.contains("`send` is not a whole function"), "{call}");
    });
}

#[test]
fn an_answer_without_places_is_refused() {
    each(|_, _, image| {
        let reason = refused(&Search::new(image), |_| Ok(Places::default()));
        assert!(reason.contains("no place"), "{reason}");
    });
}

/// The second place would replace the first, which nobody would then check.
#[test]
fn a_name_that_is_used_twice_is_refused() {
    each(|_, _, image| {
        let search = Search::new(image);
        let functions = refused(&search, |search| {
            let functions = search.image().functions();
            Ok(functions[..2]
                .iter()
                .fold(Places::default(), |places, function| {
                    places.hook("send", *function)
                }))
        });
        assert!(functions.contains("`send` is given twice"), "{functions}");
        let kinds = refused(&search, |search| {
            let function = search.image().functions()[0];
            Ok(Places::default()
                .hook("send", function)
                .call("send", function))
        });
        assert!(kinds.contains("`send` is given twice"), "{kinds}");
    });
}

#[test]
fn data_has_to_be_data_of_the_image() {
    each(|_, fixture, image| {
        let search = Search::new(image);
        for locate in [
            (|_: &Search<'_>| Ok(Places::default().data("table", Address(u64::MAX))))
                as fn(&Search<'_>) -> Result<Places, Unresolved>,
            |search| {
                let last = search.image().functions().last().unwrap().end.0;
                Ok(Places::default().data("table", Address(last + (1 << 30))))
            },
        ] {
            let reason = refused(&search, locate);
            assert!(reason.contains("`table` is outside the image"), "{reason}");
        }
        let code = refused(&search, |search| {
            let start = search.image().functions()[1].start;
            Ok(Places::default().data("table", start))
        });
        assert!(code.contains("`table` is code"), "{code}");

        thread_local! {
            static ZEROED: Cell<Address> = const { Cell::new(Address(0)) };
        }
        ZEROED.set(fixture.address("ZEROED"));
        let zeroed = one(&search, |_| {
            Ok(Places::default().data("variable", ZEROED.get()))
        });
        assert_eq!(
            zeroed.resolution(),
            &Resolution::Ready,
            "has no bytes in the file"
        );
    });
}

#[test]
fn a_line_about_a_site_names_the_anchor() {
    each(|_, _, image| {
        let search = Search::new(image);
        let ambiguous = one(&search, |_| Err(Unresolved::ambiguous("typing text", 2)));
        assert_eq!(
            ambiguous.to_string(),
            "Ambiguous { count: 2 } for \"typing text\""
        );
        let missing = one(&search, |_| Err(Unresolved::missing("typing text")));
        assert_eq!(missing.to_string(), "Missing { anchor: \"typing text\" }");
    });
}
