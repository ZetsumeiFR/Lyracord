//! What the sites share of the client, found in the same way as they are. `docs/sites/shared.md`
//! describes each function and how its signature was proven.

mod allocator;
mod calls;
mod frame;
mod interface_thread;
mod tasks;

use crate::{Locator, SharedId};

/// The locators of everything that is shared.
pub const SHARED: [Locator<SharedId>; 3] = [
    Locator::new(SharedId::Allocator, 1, allocator::locate),
    Locator::new(SharedId::InterfaceThread, 1, interface_thread::locate),
    Locator::new(SharedId::Frame, 1, frame::locate),
];
