//! Damaged files: every answer is an image or a typed error, in bounded time.

use std::time::{Duration, Instant};

use crate::support::fixtures;
use lyracord_image::{Address, Error, Image, Index};
use proptest::prelude::*;
use proptest::test_runner::{Config, TestCaseError, TestRunner};

/// Far above what a whole fixture takes, far below what an endless loop would.
const LIMIT: Duration = Duration::from_secs(20);

/// Opens the bytes and, when they still are an image, asks every question.
fn exercise(bytes: Vec<u8>) {
    let started = Instant::now();
    let length = bytes.len();
    if let Ok(image) = Image::from_bytes(bytes) {
        let index = Index::new(&image);
        assert!(index.reference_count() <= length);
        assert!(image.pointers().count() <= length);
        assert!(image.functions().len() <= length);
        index.panic_references("program.rs", 9);
        for function in image.functions().iter().take(64) {
            image.calls_from(function.start);
            index.calls_to(function.start);
            image.function_at(Address(function.end.0.wrapping_sub(1)));
        }
        for (slot, target) in image.pointers().take(64) {
            image.pointer_at(slot);
            index.references_to(target);
        }
        for edge in [0, u64::MAX, u64::from(u32::MAX)] {
            index.references_to(Address(edge));
            image.pointer_at(Address(edge));
            image.bytes(Address(edge), usize::MAX);
        }
    }
    assert!(started.elapsed() < LIMIT, "took {:?}", started.elapsed());
}

/// A fixed seed: the same files on every run and every machine.
fn check<S: Strategy>(cases: u32, strategy: S, test: impl Fn(S::Value)) {
    let config = Config {
        cases,
        failure_persistence: None,
        ..Config::default()
    };
    let mut runner = TestRunner::new_with_rng(
        config,
        proptest::test_runner::TestRng::deterministic_rng(
            proptest::test_runner::RngAlgorithm::ChaCha,
        ),
    );
    let result = runner.run(&strategy, |value| {
        test(value);
        Ok::<(), TestCaseError>(())
    });
    if let Err(error) = result {
        panic!("{error}");
    }
}

#[test]
fn a_truncated_file_gives_an_error() {
    for (variant, fixture) in fixtures() {
        // ELF keeps section headers and symbols at the end, which the reader does not use.
        let used = fixture
            .image()
            .functions()
            .iter()
            .filter_map(|function| fixture.image().file_offset(function.start))
            .map(|offset| usize::try_from(offset.0).unwrap())
            .max()
            .unwrap();
        check(150, 0..=used, |length| {
            let result = Image::from_bytes(fixture.bytes[..length].to_vec());
            assert!(result.is_err(), "{variant:?} cut at {length}");
        });
        check(100, 0..fixture.bytes.len(), |length| {
            exercise(fixture.bytes[..length].to_vec())
        });
    }
}

#[test]
fn a_changed_file_never_panics() {
    for (_, fixture) in fixtures() {
        let length = fixture.bytes.len();
        // Most bytes are code; the first pages hold the headers and tables that steer the reader.
        let positions = prop_oneof![0..1024_usize, 0..8192_usize, 0..length];
        let change = (
            positions,
            prop_oneof![Just(0_u8), Just(0xff), Just(0x7f), any::<u8>()],
        );
        check(400, prop::collection::vec(change, 1..12), |changes| {
            let mut bytes = fixture.bytes.clone();
            for (position, value) in changes {
                bytes[position] = value;
            }
            exercise(bytes);
        });
    }
}

#[test]
fn arbitrary_bytes_after_a_valid_magic_never_panic() {
    let magic = prop_oneof![
        Just(*b"\x7fELF"),
        Just([0xcf, 0xfa, 0xed, 0xfe]),
        Just([0xca, 0xfe, 0xba, 0xbe])
    ];
    check(
        400,
        (magic, prop::collection::vec(any::<u8>(), 0..2048)),
        |(magic, rest)| {
            exercise([&magic[..], &rest].concat());
        },
    );
}

#[test]
fn names_what_is_wrong() {
    assert!(matches!(
        Image::from_bytes(Vec::new()),
        Err(Error::UnknownFormat)
    ));
    assert!(matches!(
        Image::from_bytes(b"#!/bin/sh\n".to_vec()),
        Err(Error::UnknownFormat)
    ));
    let folder = tempfile::tempdir().unwrap();
    assert!(matches!(
        Image::open(folder.path()),
        Err(Error::NotAFile { .. })
    ));
    assert!(matches!(
        Image::open(folder.path().join("missing")),
        Err(Error::Open { .. })
    ));
    let empty = folder.path().join("empty");
    std::fs::write(&empty, "").unwrap();
    assert!(Image::open(&empty).is_err());
}
