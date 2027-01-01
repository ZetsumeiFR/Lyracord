//! One module for each site. This list is complete: a site gets its code in its own module.

mod code_block;
mod image_viewer;
mod message_send;
mod palette;
mod telemetry;
mod typing;
mod ui;
mod upload_name;

use crate::HostSite;

/// The sites in the order of `SiteId::ALL`.
pub static SITES: [&HostSite; 8] = [
    &message_send::SITE,
    &upload_name::SITE,
    &typing::SITE,
    &telemetry::SITE,
    &ui::SITE,
    &palette::SITE,
    &image_viewer::SITE,
    &code_block::SITE,
];
