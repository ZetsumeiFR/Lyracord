//! The reader on the two real programs it is made for. They are not in the repository:
//! `LYRACORD_TEST_ELF` and `LYRACORD_TEST_MACHO` name them, and a test without its variable
//! prints SKIPPED, which does not count as passed.
//!
//! `cargo test -p lyracord-image --release -- --ignored --nocapture --test-threads=1 real_binary`

use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

use lyracord_image::{Address, Architecture, Error, Image, Index};

fn path(variable: &str) -> Option<PathBuf> {
    let path = std::env::var_os(variable).map(PathBuf::from);
    if path.is_none() {
        println!("SKIPPED {variable} is not set");
    }
    path
}

/// The most memory this process has used so far, where the system tells.
fn peak_memory() -> String {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = |name| {
        status
            .lines()
            .find(|line| line.starts_with(name))
            .unwrap_or("not known here")
    };
    format!(
        "{}; {}; {}",
        line("VmHWM"),
        line("RssAnon"),
        line("RssFile")
    )
}

fn read(variable: &str, architecture: Architecture) {
    let Some(path) = path(variable) else { return };
    let start = Instant::now();
    let image = Image::open(&path).expect("a valid image");
    let opened = start.elapsed();
    let index = Index::new(&image);
    println!(
        "{variable}: opened in {opened:?}, indexed after {:?}",
        start.elapsed()
    );
    println!(
        "{} functions, {} pointers, {} references",
        image.functions().len(),
        image.pointers().count(),
        index.reference_count()
    );
    println!("{}", peak_memory());
    assert_eq!(image.architecture(), architecture);

    // Every function that is called at all is reached by a source inside a known function.
    let start = Instant::now();
    let step = image.functions().len() / 1000;
    let mut calls = 0;
    for function in image.functions().iter().step_by(step) {
        for call in index.calls_to(function.start) {
            let back = image.calls_from(call.source);
            let known = image.function_at(call.source).is_none()
                || back
                    .iter()
                    .any(|back| back.source == call.source && back.target == Some(function.start));
            assert!(known, "{} calls {}", call.source, function.start);
            calls += 1;
        }
    }
    assert!(calls > 1000, "only {calls} calls to a thousand functions");
    println!(
        "{calls} calls checked in both directions in {:?}",
        start.elapsed()
    );

    panic_locations(&image, &index);
}

/// Takes panic locations from the pointers alone, then asks for them by file and column.
fn panic_locations(image: &Image, index: &Index<'_>) {
    let location = |slot: Address, text: Address| -> Option<(String, u32)> {
        let rest = image.bytes(Address(slot.0 + 8), 16)?;
        let number = |at: usize| u32::from_le_bytes(rest[at..at + 4].try_into().unwrap());
        let (length, line, column) = (number(0) as usize, number(8), number(12));
        let plausible = (6..300).contains(&length) && (1..100_000).contains(&line);
        let name = std::str::from_utf8(image.bytes(text, length)?).ok()?;
        (plausible && (1..1000).contains(&column) && name.ends_with(".rs") && number(4) == 0)
            .then(|| (name.to_owned(), column))
    };
    let all: Vec<_> = image
        .pointers()
        .filter_map(|(slot, text)| Some((slot, location(slot, text)?)))
        .collect();
    let start = Instant::now();
    let mut referenced = 0;
    let sample: Vec<_> = all.iter().step_by((all.len() / 40).max(1)).collect();
    for (slot, (file, column)) in &sample {
        let found = image.panic_locations(file, *column);
        assert!(
            found.iter().any(|found| found.address == *slot),
            "{slot} is not found again"
        );
        let users = index.panic_references(file, *column);
        referenced += usize::from(users.iter().any(|user| user.location.address == *slot));
    }
    println!(
        "{} panic locations; {referenced} of {} have code that refers to them; {:?} for each",
        all.len(),
        sample.len(),
        start.elapsed() / u32::try_from(sample.len()).unwrap()
    );
    assert!(referenced * 2 > sample.len());
}

#[test]
#[ignore = "needs LYRACORD_TEST_ELF"]
fn real_binary_elf() {
    read("LYRACORD_TEST_ELF", Architecture::X86_64);
}

#[test]
#[ignore = "needs LYRACORD_TEST_MACHO"]
fn real_binary_macho() {
    read("LYRACORD_TEST_MACHO", Architecture::Arm64);
}

#[test]
#[ignore = "needs LYRACORD_TEST_ELF and LYRACORD_TEST_MACHO"]
fn real_binary_truncated() {
    for variable in ["LYRACORD_TEST_ELF", "LYRACORD_TEST_MACHO"] {
        let Some(path) = path(variable) else { continue };
        let mut copy = tempfile::NamedTempFile::new().unwrap();
        let source = std::fs::File::open(path).unwrap();
        std::io::copy(&mut std::io::Read::take(source, 10 << 20), &mut copy).unwrap();
        copy.flush().unwrap();
        let error = Image::open(copy.path())
            .err()
            .expect("a cut file is no image");
        println!("{variable} cut at 10 MiB: {error}");
        assert!(matches!(error, Error::Truncated(_)), "{error:?}");
    }
}
