//! Every query on the fixture program, compared with its symbol table and its source.

use std::collections::BTreeSet;

use crate::support::{Fixture, Variant, fixtures};
use lyracord_image::{Address, Call, Image, Index, ReferenceKind};

const SOURCE: &str = include_str!("program/program.rs");

/// The names of the functions whose references have this kind, from the symbol table.
fn users<'f>(
    fixture: &'f Fixture,
    index: &Index<'_>,
    target: Address,
    kind: ReferenceKind,
) -> BTreeSet<&'f str> {
    index
        .references_to(target)
        .into_iter()
        .filter(|reference| reference.kind == kind)
        .map(|reference| fixture.owner(reference.source))
        .collect()
}

fn each(check: impl Fn(Variant, &Fixture, &Image)) {
    assert!(fixtures().len() >= 2, "no format could be built");
    for (variant, fixture) in fixtures() {
        println!("{variant:?}");
        check(*variant, fixture, &fixture.image());
    }
}

/// Line and column of a panic in the fixture source, counted from its text.
fn panic_position(message: &str) -> (u32, u32) {
    let needle = format!("panic!(\"{message}\")");
    let (line, text) = SOURCE
        .lines()
        .enumerate()
        .find(|(_, text)| text.contains(&needle))
        .expect("the panic");
    let column = text.find(&needle).expect("found above");
    (
        u32::try_from(line).unwrap() + 1,
        u32::try_from(column).unwrap() + 1,
    )
}

#[test]
fn finds_bytes_at_the_symbol_that_holds_them() {
    each(|_, fixture, image| {
        assert_eq!(
            image.find("lyracord fixture text é end"),
            [fixture.address("KNOWN_TEXT")]
        );
        assert_eq!(
            image.find([0x88, 0x77, 0x66, 0x55, 0x44, 0x33, 0x22, 0x11]),
            [fixture.address("COUNTER")]
        );
        assert_eq!(image.find("a text that is not there"), []);
        assert_eq!(image.find(""), []);
    });
}

#[test]
fn identifies_a_build_only_by_what_the_linker_wrote() {
    each(|variant, fixture, image| {
        let written = matches!(variant, Variant::ElfRela | Variant::MachoChained);
        assert_eq!(image.build_id().is_some(), written, "{variant:?}");
        assert_eq!(image.build_id(), fixture.build_id.as_deref());
    });
}

#[test]
fn finds_matches_that_overlap() {
    each(|_, fixture, image| {
        let start = fixture.address("REPEATED").0;
        let expected = [0, 2, 7].map(|distance| Address(start + distance));
        assert_eq!(image.find("xyxy"), expected);
    });
}

#[test]
fn a_function_does_not_hold_its_end() {
    each(|variant, fixture, image| {
        for function in image.functions() {
            if let Some(next) = image.function_at(function.end) {
                assert_eq!(next.start, function.end);
            }
        }
        let last = image.functions().last().expect("the fixture has functions");
        assert_eq!(image.function_at(last.end), None);
        // Data right after a function, which only ELF tells apart from it.
        if matches!(variant, Variant::ElfRela | Variant::ElfRelr) {
            let function = image
                .function_at(fixture.address("calls_every_way"))
                .unwrap();
            assert_eq!(function.end, fixture.address("after_calls_every_way"));
            assert_eq!(image.function_at(function.end), None);
        }
    });
}

#[test]
fn resolves_only_calls_that_lead_to_a_function_of_the_image() {
    each(|variant, fixture, image| {
        let found: Vec<_> = image
            .calls_from(fixture.address("calls_every_way"))
            .into_iter()
            .map(|call| {
                let target = call.target.map(|target| fixture.owner(target));
                (target, call.slot == Some(fixture.address("FUNCTION_TABLE")))
            })
            .collect();
        let expected: &[_] = match variant {
            Variant::ElfRela | Variant::ElfRelr => &[
                (Some("callee_one"), false),
                (Some("callee_one"), true),
                (Some("callee_one"), true),
                (Some("callee_one"), true),
                (Some("callee_one"), true),
                (Some("stub_fs"), false),
                (Some("stub_marked_gs"), false),
                (Some("stub_eip"), false),
                (Some("stub_far"), false),
            ],
            Variant::MachoChained | Variant::MachoRebase => &[
                (Some("callee_one"), false),
                (Some("callee_one"), true),
                (Some("callee_one"), false),
                (Some("callee_one"), true),
                (Some("callee_one"), false),
                (Some("stub_half"), false),
                (Some("stub_data"), false),
                (Some("stub_literal"), false),
            ],
        };
        assert_eq!(found, expected);
    });
}

/// Asked from both ends, each call has to give the same answer.
#[test]
fn calls_from_and_calls_to_agree() {
    each(|_, _, image| {
        let index = Index::new(image);
        let forward: BTreeSet<_> = image
            .functions()
            .iter()
            .flat_map(|function| image.calls_from(function.start))
            .collect();
        let code = image
            .functions()
            .iter()
            .flat_map(|function| function.start.0..function.end.0);
        let targets: BTreeSet<_> = code
            .chain(forward.iter().filter_map(|call| Some(call.target?.0)))
            .collect();
        let reverse: BTreeSet<_> = targets
            .into_iter()
            .flat_map(|target| {
                index
                    .calls_to(Address(target))
                    .into_iter()
                    .map(move |found| Call {
                        source: found.source,
                        kind: found.kind,
                        target: Some(Address(target)),
                        slot: found.slot,
                    })
            })
            // Code outside every function, such as a stub, has no forward query.
            .filter(|call| image.function_at(call.source).is_some())
            .collect();
        assert!(forward.len() > 10);
        for call in forward.iter().filter(|call| call.target.is_some()) {
            assert!(reverse.contains(call), "only calls_from gives {call:?}");
        }
        for call in reverse.difference(&forward) {
            // A call to a stub also answers for the stub itself, and there names no slot.
            let leads_on = forward.iter().find(|found| found.source == call.source);
            assert!(leads_on.is_some(), "only calls_to gives {call:?}");
            assert_eq!(call.slot, None, "{call:?} instead of {leads_on:?}");
        }
    });
}

#[test]
fn gives_no_bytes_for_memory_that_starts_as_zero() {
    each(|_, fixture, image| {
        assert_eq!(image.bytes(fixture.address("ZEROED"), 8), None);
        assert_eq!(image.file_offset(fixture.address("ZEROED")), None);
        assert_eq!(
            image.bytes(fixture.address("KNOWN_TEXT"), 8),
            Some(&b"lyracord"[..])
        );
    });
}

#[test]
fn lists_the_slots_that_hold_a_pointer() {
    each(|_, fixture, image| {
        let table = fixture.address("FUNCTION_TABLE");
        let within = |target: &str| -> Vec<u64> {
            image
                .pointer_slots(fixture.address(target))
                .into_iter()
                .filter(|slot| (table.0..table.0 + 24).contains(&slot.0))
                .map(|slot| slot.0 - table.0)
                .collect()
        };
        assert_eq!(within("callee_one"), [0, 16]);
        assert_eq!(within("callee_two"), [8]);
        let pointer = fixture.address("TEXT_POINTER");
        assert!(
            image
                .pointer_slots(fixture.address("KNOWN_TEXT"))
                .contains(&pointer)
        );
        assert_eq!(
            image.pointer_at(pointer),
            Some(fixture.address("KNOWN_TEXT"))
        );
        assert_eq!(image.pointer_at(fixture.address("COUNTER")), None);
    });
}

#[test]
fn bounds_functions_as_the_symbol_table_does() {
    each(|_, fixture, image| {
        for name in [
            "callee_one",
            "callee_two",
            "calls_both",
            "panics_first",
            "reads_text",
            "main",
        ] {
            let start = fixture.address(name);
            let function = image.function_at(start).expect(name);
            assert_eq!(function.start, start, "{name}");
            assert!(function.end > start, "{name}");
            if let Some(size) = fixture.size(name) {
                assert_eq!(function.end.0 - start.0, size, "{name}");
            }
            let last = Address(function.end.0 - 1);
            assert_eq!(fixture.owner(last), name);
            assert_eq!(image.function_at(last), Some(function));
        }
        assert_eq!(image.function_at(fixture.address("COUNTER")), None);
    });
}

#[test]
fn finds_code_that_uses_an_address() {
    each(|_, fixture, image| {
        let index = Index::new(image);
        let text = fixture.address("KNOWN_TEXT");
        assert!(users(fixture, &index, text, ReferenceKind::Address).contains("reads_text"));
        // The function loads the pointer to the text, so it refers to the text through that slot.
        let through: Vec<_> = index
            .references_to(text)
            .into_iter()
            .filter(|reference| reference.slot == Some(fixture.address("TEXT_POINTER")))
            .map(|reference| fixture.owner(reference.source))
            .collect();
        assert_eq!(through, ["reads_text_pointer"]);
        let counter = fixture.address("COUNTER");
        assert!(users(fixture, &index, counter, ReferenceKind::Read).contains("reads_counter"));
        assert!(!users(fixture, &index, counter, ReferenceKind::Read).contains("writes_counter"));
        assert!(users(fixture, &index, counter, ReferenceKind::Write).contains("writes_counter"));
        assert!(!users(fixture, &index, counter, ReferenceKind::Write).contains("reads_counter"));
    });
}

#[test]
fn finds_calls_to_a_function() {
    each(|variant, fixture, image| {
        let index = Index::new(image);
        let callers = |target: &str, kind: ReferenceKind| -> BTreeSet<&str> {
            index
                .calls_to(fixture.address(target))
                .into_iter()
                .filter(|call| call.kind == kind)
                .map(|call| fixture.owner(call.source))
                .collect()
        };
        assert_eq!(
            callers("callee_one", ReferenceKind::Call),
            ["calls_both", "calls_every_way", "calls_stub"].into()
        );
        let stub = match variant {
            Variant::ElfRela | Variant::ElfRelr => "stub_marked",
            Variant::MachoChained | Variant::MachoRebase => "stub_far",
        };
        assert_eq!(
            callers("callee_one", ReferenceKind::Jump),
            [stub, "stub_of_one", "stub_plain"].into()
        );
        assert_eq!(
            callers("callee_two", ReferenceKind::Call),
            ["calls_both", "calls_through_slot"].into()
        );
        assert_eq!(
            callers("callee_two", ReferenceKind::Jump),
            ["tail_calls_two"].into()
        );
        assert_eq!(callers("calls_both", ReferenceKind::Call), ["main"].into());
    });
}

#[test]
fn finds_calls_from_a_function() {
    each(|_, fixture, image| {
        let callees = |name: &str| -> Vec<Option<&str>> {
            image
                .calls_from(fixture.address(name))
                .into_iter()
                .map(|call| call.target.map(|target| fixture.owner(target)))
                .collect()
        };
        assert_eq!(
            callees("calls_both"),
            [Some("callee_one"), Some("callee_two")]
        );
        assert_eq!(callees("calls_through_slot"), [Some("callee_two")]);
        assert_eq!(callees("tail_calls_two"), [Some("callee_two")]);
        assert_eq!(callees("calls_stub"), [Some("callee_one")]);
        assert_eq!(callees("callee_one"), []);
        // Another library's function has a slot, but no address in this image.
        let external = image.calls_from(fixture.address("calls_external"));
        assert_eq!(external.len(), 1);
        assert_eq!(external[0].target, None);
        assert!(external[0].slot.is_some());
    });
}

#[test]
fn finds_calls_to_another_library_by_name() {
    each(|variant, fixture, image| {
        let index = Index::new(image);
        let (name, is_known) = match variant {
            Variant::ElfRela | Variant::ElfRelr => ("getpid", true),
            Variant::MachoChained => ("_getpid", true),
            Variant::MachoRebase => ("_getpid", false),
        };
        let callers: Vec<_> = index
            .calls_to_import(name)
            .into_iter()
            .map(|call| (fixture.owner(call.source), call.slot))
            .collect();
        let slots = image.import_slots(name);
        assert_eq!(slots.len(), usize::from(is_known));
        let expected: Vec<_> = slots
            .iter()
            .map(|slot| ("calls_external", Some(*slot)))
            .collect();
        // Mach-O code may reach the slot through a stub, which is listed as well.
        let callers: Vec<_> = callers
            .into_iter()
            .filter(|(owner, _)| *owner == "calls_external")
            .collect();
        assert_eq!(callers, expected);
        assert_eq!(image.import_slots("getpi"), []);
        assert_eq!(image.import_slots(""), []);
    });
}

#[test]
fn finds_code_that_refers_to_a_panic_location() {
    each(|_, fixture, image| {
        let index = Index::new(image);
        for (message, function) in [
            ("planned one", "panics_first"),
            ("planned two", "panics_second"),
        ] {
            let (line, column) = panic_position(message);
            let found = index.panic_references("program.rs", column);
            let matching: Vec<_> = found
                .iter()
                .filter(|found| found.location.line == line)
                .collect();
            assert!(!matching.is_empty(), "{message}");
            for found in matching {
                // The compiler may inline the panic into a caller of the function.
                assert!([function, "main"].contains(&fixture.owner(found.reference.source)));
            }
            assert!(
                found
                    .iter()
                    .any(|found| fixture.owner(found.reference.source) == function)
            );
        }
        assert_eq!(index.panic_references("program.rs", 77), []);
        assert_eq!(
            index.panic_references("other.rs", panic_position("planned one").1),
            []
        );
    });
}

#[test]
fn gives_the_same_index_on_one_thread_and_on_several() {
    each(|_, fixture, image| {
        let several = Index::new(image);
        let one = Index::with_threads(image, std::num::NonZeroUsize::MIN);
        assert_eq!(one.reference_count(), several.reference_count());
        for name in ["callee_one", "callee_two", "KNOWN_TEXT", "COUNTER"] {
            let target = fixture.address(name);
            assert_eq!(
                one.references_to(target),
                several.references_to(target),
                "{name}"
            );
        }
    });
}

#[test]
fn converts_between_file_and_image() {
    each(|_, fixture, image| {
        let text = fixture.address("KNOWN_TEXT");
        let offset = image.file_offset(text).expect("stored in the file");
        let start = usize::try_from(offset.0).unwrap();
        assert!(fixture.bytes[start..].starts_with(b"lyracord fixture text"));
        assert_eq!(image.address_of_offset(offset), Some(text));
        assert_eq!(image.memory_address(text), None, "a file is not in memory");
    });
}
