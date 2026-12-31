//! The framework on this test program itself, in memory and from its file.

#![allow(unsafe_code)]
#![cfg(any(
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64")
))]

#[path = "files/program/code.rs"]
mod code;

use std::num::NonZeroUsize;

use lyracord_api::SiteId;
use lyracord_image::{Address, Function, Image, MemoryAddress};
use lyracord_locate::{
    Cache, Locator, Places, Resolution, Search, absolute_addresses, outside_jumps, resolve,
};

fn both() -> (Image, Image) {
    let path = std::env::current_exe().expect("this program has a file");
    let file = Image::open(path).expect("this program is a valid image");
    // SAFETY: nothing changes this program's code or constants while the test runs.
    let live = unsafe { Image::current_process() }.expect("this program is in memory");
    (file, live)
}

fn memory(function: unsafe extern "C" fn()) -> usize {
    function as usize
}

fn image_function(live: &Image, function: unsafe extern "C" fn()) -> Function {
    let address = live
        .address_of_memory(MemoryAddress(memory(function) as u64))
        .expect("in this program");
    live.function_at(address).expect("a known function")
}

#[test]
fn outside_jumps_become_addresses_of_this_process() {
    let (file, live) = both();
    let (file, search) = (
        Search::new(&file),
        Search::with_threads(&live, NonZeroUsize::MIN),
    );
    let split = image_function(&live, code::split);
    let jumps = outside_jumps(&search, split);
    assert_eq!(jumps, outside_jumps(&file, split));
    assert_eq!(
        absolute_addresses(&live, &jumps),
        Some(vec![memory(code::split) + 8])
    );
    assert_eq!(
        outside_jumps(&search, image_function(&live, code::split_marked)),
        []
    );
    assert_eq!(absolute_addresses(&live, &[Address(u64::MAX)]), None);
    for function in code::ALL {
        let start = image_function(&live, function).start;
        assert_eq!(
            absolute_addresses(&live, &[start]),
            Some(vec![memory(function)])
        );
    }
}

/// What was found in the file is used in the process, and the other way round.
#[test]
fn a_file_and_its_process_share_one_cache() {
    let (file, live) = both();
    if file.build_id().is_none() {
        println!("SKIPPED this program was linked without a build id");
        return;
    }
    let found = [Locator::new(SiteId::Typing, 1, |_| {
        // SAFETY: as in `both`.
        let live = unsafe { Image::current_process() }.expect("this program is in memory");
        Ok(Places::default().hook("typing", image_function(&live, code::clean)))
    })];
    let forbidden = [Locator::new(SiteId::Typing, 1, |_| {
        panic!("searched again")
    })];
    for (first, second) in [(&file, &live), (&live, &file)] {
        let folder = tempfile::tempdir().unwrap();
        let cache = Cache::new(folder.path());
        let saved = resolve(&Search::new(first), &found, Some(&cache));
        assert_eq!(saved.sites[0].resolution(), &Resolution::Ready);
        let read = resolve(&Search::new(second), &forbidden, Some(&cache));
        assert_eq!(
            read.sites[0].places().function("typing"),
            Some(image_function(&live, code::clean))
        );
    }
}
