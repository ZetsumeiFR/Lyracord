//! Many small C functions with computed jumps, compiled by the local gcc. Each one that the search calls
//! free of ways back is run in another process, as it is and hooked, and has to give the same.
//!
//! Each run also goes step by step and looks for a computed jump into the first nine bytes: the engine may
//! replace fewer, and then the results are right by luck.
//!
//! `cargo test -p lyracord-locate --test generated`, and the long run with `-- --ignored --nocapture long`

#![allow(unsafe_code)]
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

mod source;
mod watch;

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use lyracord_image::{Address, Image};
use lyracord_locate::{Search, outside_jumps};
use object::{Object, ObjectSymbol};

use source::Generator;
use watch::{Library, Program};

/// What a run has to make: gcc's own levels, and single steps that bring the loop to the entry more often.
const FLAGS: [&[&str]; 10] = [
    &["-O0"],
    &["-O1"],
    &["-O2"],
    &["-O3"],
    &["-Os"],
    &["-O2", "-fno-gcse"],
    &["-O2", "-fno-gcse", "-fno-move-loop-invariants"],
    &["-O3", "-fno-gcse", "-fno-tree-ch", "-fno-jump-tables"],
    &["-Os", "-fno-crossjumping", "-fno-tree-pre"],
    &["-O2", "-fno-gcse", "-fcf-protection=full"],
];

/// Many tables in one file end up side by side, and then hide what the search makes of a single one.
const SIZES: [usize; 2] = [40, 2];

const LIBRARY: &str = "LYRACORD_TEST_LIBRARY";

#[derive(Default, Debug)]
struct Counts {
    functions: usize,
    ready: usize,
    /// Ready functions whose own code jumps by name into the first bytes, which the engine refuses.
    refused_by_engine: usize,
    hooked: usize,
}

/// Generates so many functions from a seed, and checks those that come out as ready.
fn check(seed: u64, flags: &[&str], functions: usize, counts: &mut Counts) {
    let folder = tempfile::tempdir().expect("a folder");
    let (source, library) = (folder.path().join("f.c"), folder.path().join("f.so"));
    let mut generator = Generator::new(seed);
    std::fs::write(&source, generator.functions(functions)).expect("the source");
    let compiled = Command::new("gcc")
        .args(["-shared", "-fPIC", "-w", "-fcf-protection=none", "-o"])
        .arg(&library)
        .args(flags)
        .arg(&source)
        .output()
        .expect("gcc is needed for this test");
    let error = String::from_utf8_lossy(&compiled.stderr);
    assert!(compiled.status.success(), "seed {seed} {flags:?}: {error}");

    let ready = ready(&library, counts);
    std::fs::write(folder.path().join("ready"), ready.join("\n")).expect("the list");
    let checked = Command::new(std::env::current_exe().expect("this test binary"))
        .args(["--exact", "helper", "--ignored", "--nocapture"])
        .env(LIBRARY, &library)
        .output()
        .expect("a second process");
    let output = String::from_utf8_lossy(&checked.stdout);
    // A crash ends the output in the middle of the function that caused it.
    let wrong: Vec<_> = output
        .lines()
        .filter(|line| line.contains("WRONG"))
        .collect();
    if !checked.status.success() || !wrong.is_empty() {
        let last = output.lines().rev().find(|line| line.contains("function "));
        let text = std::fs::read_to_string(&source).expect("the source");
        panic!(
            "seed {seed} {flags:?}: {wrong:?}, {}, last {last:?}\n{text}",
            checked.status
        );
    }
    let count = |what: &str| output.lines().filter(|line| line.ends_with(what)).count();
    counts.refused_by_engine += count("refused");
    counts.hooked += count("hooked");
}

fn ready(library: &Path, counts: &mut Counts) -> Vec<String> {
    let image = Image::open(library).expect("a valid image");
    let search = Search::new(&image);
    let bytes = std::fs::read(library).expect("the library");
    let file = object::File::parse(&*bytes).expect("a valid file");
    let names: BTreeMap<_, _> = file
        .dynamic_symbols()
        .filter_map(|symbol| Some((symbol.name().ok()?.to_owned(), symbol.address())))
        .filter(|(name, _)| name.starts_with("generated_"))
        .collect();
    counts.functions += names.len();
    let mut ready = Vec::new();
    for (name, address) in names {
        let function = image.function_at(Address(address)).expect("a function");
        if outside_jumps(&search, function).is_empty() {
            ready.push(format!("{name} {}", function.end.0 - function.start.0));
        }
    }
    counts.ready += ready.len();
    ready
}

#[test]
fn a_ready_function_gives_the_same_when_it_is_hooked() {
    let mut counts = Counts::default();
    for (seed, flags) in (1..).zip(FLAGS) {
        check(seed, flags, SIZES[0], &mut counts);
    }
    // A helper reads the middle of a table whose last entry leads to the first bytes.
    check(1290, &["-O2", "-fno-gcse"], SIZES[1], &mut counts);
    println!("{counts:?}");
    // Otherwise the search would only have to refuse everything.
    assert!(counts.ready * 20 > counts.functions, "{counts:?}");
    assert_eq!(counts.hooked + counts.refused_by_engine, counts.ready);
}

#[test]
#[ignore = "takes a minute or more"]
fn a_ready_function_gives_the_same_when_it_is_hooked_long() {
    let seeds: u64 =
        std::env::var("LYRACORD_TEST_SEEDS").map_or(40, |seeds| seeds.parse().expect("a number"));
    let next = AtomicU64::new(0);
    let all = u64::try_from(FLAGS.len()).unwrap() * seeds;
    std::thread::scope(|scope| {
        let workers = [(); 2].map(|()| {
            scope.spawn(|| {
                let mut counts = Counts::default();
                loop {
                    let run = next.fetch_add(1, Ordering::Relaxed);
                    if run >= all {
                        return counts;
                    }
                    let number = usize::try_from(run).unwrap();
                    let flags = FLAGS[number % FLAGS.len()];
                    let functions = SIZES[number / FLAGS.len() % SIZES.len()];
                    check(1000 + run, flags, functions, &mut counts);
                }
            })
        });
        for worker in workers {
            println!("{:?}", worker.join().expect("no wrong function"));
        }
    });
}

#[test]
#[ignore = "the second process of the other tests in this file, not a test"]
fn helper() {
    let library = std::env::var_os(LIBRARY).expect(LIBRARY);
    let list = Path::new(&library).with_file_name("ready");
    let loaded = Library::open(Path::new(&library));
    for line in std::fs::read_to_string(list).expect("the list").lines() {
        let (name, length) = line.split_once(' ').expect("a name and a length");
        // The harness prints without an end of line before the first one.
        println!("\nfunction {name}");
        let program = Program {
            function: loaded.function(name),
            length: length.parse().expect("a length"),
        };
        let expected = program.results();
        if let Some(wrong) = program.computed_jump_into_the_first_bytes() {
            println!("{name} WRONG: {wrong}");
            continue;
        }
        println!("{name} {}", program.hooked(&expected));
    }
}
