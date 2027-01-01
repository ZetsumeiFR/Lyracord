//! What a pin holds: the result for one site, or for one of the things that sites share, in one build. Addresses and Lyracord's own names only,
//! never code, text or disassembly of the client.

use std::fmt::Write;
use std::path::{Path, PathBuf};

use lyracord_api::SiteId;
use lyracord_image::{Function, Image};
use lyracord_locate::{Place, SHARED, SITES, Search, Site, Subject, resolve};

/// Where the pins of a build are: `pins/<platform>-<version>`, with the names that the Phoenix
/// store gives the folders above a program: `<platform>/<version>/files/...`.
pub fn folder(program: &Path) -> PathBuf {
    let build = program
        .ancestors()
        .find(|folder| folder.file_name().is_some_and(|name| name == "files"))
        .and_then(Path::parent);
    let name = |folder: Option<&Path>| Some(folder?.file_name()?.to_str()?.to_owned());
    let (Some(version), Some(platform)) = (name(build), name(build.and_then(Path::parent))) else {
        panic!("{} is not in a Phoenix store", program.display());
    };
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("pins")
        .join(format!("{platform}-{version}"))
}

/// Name and content of each file. What sites share has `shared-` in front.
pub fn pins(program: &Path) -> Vec<(String, String)> {
    let image = Image::open(program).unwrap_or_else(|error| panic!("{error}"));
    let build_id: String = image
        .build_id()
        .expect("a build id")
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let search = Search::new(&image);
    let sites = resolve(&search, &SITES, None).sites;
    assert_eq!(sites.len(), SiteId::ALL.len());
    let sites = sites
        .iter()
        .map(|site| (format!("{}.txt", site.id()), pin(&build_id, site)));
    let shared = resolve(&search, &SHARED, None).sites;
    let shared = shared.iter().map(|shared| {
        let name = shared.id().name();
        (format!("shared-{name}.txt"), pin(&build_id, shared))
    });
    sites.chain(shared).collect()
}

pub fn pin<I: Subject>(build_id: &str, site: &Site<I>) -> String {
    let mut text = format!("build {build_id}\n{site}\n");
    for (name, place) in site.places().iter() {
        match place {
            Place::Hook(Function { start, end }) => writeln!(text, "hook {name} {start} to {end}"),
            Place::Call(Function { start, end }) => writeln!(text, "call {name} {start} to {end}"),
            Place::Data(address) => writeln!(text, "data {name} {address}"),
        }
        .expect("writing to a string");
    }
    text
}
