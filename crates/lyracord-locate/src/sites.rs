//! One module for each site. This list is complete: a site gets its locator in its own module.

mod code_block;
mod image_viewer;
mod message_send;
mod palette;
mod telemetry;
mod typing;
mod ui;
mod upload_name;

use crate::Locator;

/// The locators of all sites, in the order of `SiteId::ALL`.
pub const SITES: [Locator; 8] = [
    message_send::LOCATOR,
    upload_name::LOCATOR,
    typing::LOCATOR,
    telemetry::LOCATOR,
    ui::LOCATOR,
    palette::LOCATOR,
    image_viewer::LOCATOR,
    code_block::LOCATOR,
];
