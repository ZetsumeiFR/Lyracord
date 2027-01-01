//! The framework on small programs that the tests compile, for both formats.

mod cache;
mod jumps;
mod processes;
mod resolutions;
mod shared;
mod shared_facts;
/// Compiles `tests/files/program/program.rs`, as the tests of the reader do with theirs.
#[path = "../../../lyracord-image/tests/files/support.rs"]
#[allow(dead_code, reason = "the tests of the reader use the rest")]
mod support;

use lyracord_image::{Function, Image, Index};
use lyracord_locate::{Places, Search, Unresolved, exactly_one};

use support::{Fixture, Variant, fixtures};

fn each(check: impl Fn(Variant, &Fixture, &Image)) {
    assert!(fixtures().len() >= 2, "no format could be built");
    for (variant, fixture) in fixtures() {
        println!("{variant:?}");
        check(*variant, fixture, &fixture.image());
    }
}

/// A locator as a later site writes one: a text, the code that refers to it, one function.
fn locate_sends(search: &Search<'_>) -> Result<Places, Unresolved> {
    let text = exactly_one("send text", search.image().find("lyracord fixture: sends."))?;
    let function = exactly_one("function of the send text", users(search.index(), text))?;
    Ok(Places::default().hook("send", function).data("text", text))
}

fn users(index: &Index<'_>, text: lyracord_image::Address) -> Vec<Function> {
    index
        .references_to(text)
        .into_iter()
        .filter_map(|reference| index.image().function_at(reference.source))
        .collect()
}
