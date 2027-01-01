//! Locators for texts in the program that contains this module, one for every kind of answer.

use std::hint::black_box;

use lyracord_api::SiteId;
use lyracord_image::Address;
use lyracord_locate::{Locator, Places, Search, Unresolved, exactly_one};

#[used]
static ONCE: [u8; 28] = *b"lyracord check fixture: once";
#[used]
static TWICE: [[u8; 28]; 2] = [*b"lyracord check fixture: two."; 2];

pub const SITES: [Locator; 8] = [
    Locator::new(SiteId::MessageSend, 1, |search| {
        let text = exactly_one("message text", find(search, "ecno"))?;
        Ok(Places::default().data("text", text))
    }),
    Locator::new(SiteId::UploadName, 1, |_| {
        Err(Unresolved::incompatible("takes four arguments"))
    }),
    Locator::new(SiteId::Typing, 1, |search| {
        let text = exactly_one("typing text", find(search, ".owt"))?;
        Ok(Places::default().data("text", text))
    }),
    Locator::new(SiteId::Telemetry, 1, |search| {
        let text = exactly_one("telemetry text", find(search, "enon"))?;
        Ok(Places::default().data("text", text))
    }),
    Locator::not_implemented(SiteId::Ui),
    Locator::not_implemented(SiteId::Palette),
    Locator::not_implemented(SiteId::ImageViewer),
    Locator::not_implemented(SiteId::CodeBlock),
];

/// Finds a fixture text by its end, written backwards: the program also contains what it looks for.
fn find(search: &Search<'_>, end: &str) -> Vec<Address> {
    let backwards = [end, " :erutxif kcehc drocaryl"].concat();
    let text: Vec<u8> = black_box(backwards).bytes().rev().collect();
    search.image().find(text)
}
