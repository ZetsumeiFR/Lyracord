//! The results on the two real programs, compared with the pins in `pins/`. The programs are not
//! in the repository: `LYRACORD_TEST_ELF` and `LYRACORD_TEST_MACHO` name them in a Phoenix store.
//! A test without its variable prints SKIPPED and fails, so that it never counts as passed.
//!
//! `cargo test -p lyracord-locate --release --test pins -- --ignored`

use std::collections::BTreeMap;
use std::path::Path;

use lyracord_api::SiteId;
use lyracord_image::{Function, Image};
use lyracord_locate::{Locator, Places, Search, Unresolved, resolve};

mod format;

fn compare(variable: &str) {
    let Some(program) = std::env::var_os(variable) else {
        panic!("SKIPPED {variable} is not set");
    };
    let program = Path::new(&program);
    let folder = format::folder(program);
    let entries = std::fs::read_dir(&folder).unwrap_or_else(|error| {
        panic!("no pins in {}: {error}", folder.display());
    });
    let pinned: BTreeMap<_, _> = entries
        .map(|entry| {
            let entry = entry.expect("an entry");
            let name = entry.file_name().into_string().expect("UTF-8");
            (name, std::fs::read_to_string(entry.path()).expect("a pin"))
        })
        .collect();
    assert_eq!(
        format::pins(program)
            .into_iter()
            .collect::<BTreeMap<_, _>>(),
        pinned,
        "if the new results (left) are right, write them with \
         `cargo run -p lyracord-locate --release --example write-pins`"
    );
}

#[test]
#[ignore = "needs LYRACORD_TEST_ELF"]
fn real_binary_elf_matches_its_pins() {
    compare("LYRACORD_TEST_ELF");
}

#[test]
#[ignore = "needs LYRACORD_TEST_MACHO"]
fn real_binary_macho_matches_its_pins() {
    compare("LYRACORD_TEST_MACHO");
}

#[test]
fn a_pin_names_places_and_failed_anchors() {
    let program = std::env::current_exe().expect("this program has a file");
    let image = Image::open(program).expect("this program is a valid image");
    let locators = [
        Locator::new(SiteId::Typing, 1, |_| {
            Err(Unresolved::ambiguous("typing text", 2))
        }),
        Locator::new(SiteId::Ui, 1, |search| {
            Ok(Places::default().call("draw", search.image().functions()[0]))
        }),
    ];
    let sites = resolve(&Search::new(&image), &locators, None).sites;
    assert_eq!(
        format::pin("id", &sites[0]),
        "build id\nAmbiguous { count: 2 } for \"typing text\"\n"
    );
    let Function { start, end } = image.functions()[0];
    assert_eq!(
        format::pin("id", &sites[1]),
        format!("build id\nReady\ncall draw {start} to {end}\n")
    );
}
