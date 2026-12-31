//! Chooses free places for a trampoline page inside a window of reach.

use crate::plan::Window;
use crate::sys::Region;

/// Below this nothing is mapped on purpose (Linux `mmap_min_addr`, the macOS zero page).
const FLOOR: u64 = 1 << 20;
/// The top of the 47-bit user address space both platforms give a process.
const CEILING: u64 = 1 << 47;

/// Page-aligned starts of free ranges inside `window`, nearest to `near` first. For each gap both
/// its nearest and its farthest usable page are listed, so a caller that refuses places can still
/// find one at the edge of reach.
pub(crate) fn candidates(regions: &[Region], window: Window, page: u64, near: u64) -> Vec<u64> {
    let mut sorted: Vec<(u64, u64)> = regions
        .iter()
        .map(|region| (region.start, region.end))
        .collect();
    sorted.sort_unstable();
    let mut gaps = Vec::with_capacity(sorted.len() + 1);
    let mut free_from = FLOOR;
    for (start, end) in sorted {
        if start > free_from {
            gaps.push((free_from, start));
        }
        free_from = free_from.max(end);
    }
    gaps.push((free_from, CEILING));
    let mut places = Vec::new();
    for (start, end) in gaps {
        let lowest = start
            .next_multiple_of(page)
            .max(window.lo.next_multiple_of(page));
        let Some(last) = end.checked_sub(page) else {
            continue;
        };
        let highest = (last.min(window.hi) / page) * page;
        if lowest > highest {
            continue;
        }
        let nearest = ((near / page) * page).clamp(lowest, highest);
        let farthest = if nearest - lowest > highest - nearest {
            lowest
        } else {
            highest
        };
        places.push(nearest);
        if farthest != nearest {
            places.push(farthest);
        }
    }
    places.sort_unstable_by_key(|place| place.abs_diff(near));
    places
}

#[cfg(test)]
mod tests {
    use super::{Region, Window, candidates};
    use crate::sys::Prot;

    fn region(start: u64, end: u64) -> Region {
        Region {
            start,
            end,
            prot: Prot(0),
        }
    }

    #[test]
    fn places_are_free_whole_pages_inside_the_window_nearest_first() {
        let regions = [
            region(0x10_0000, 0x40_0000),
            region(0x40_2000, 0x50_0000),
            region(0x60_0000, 0x70_0000),
        ];
        let window = Window {
            lo: 0x20_0000,
            hi: 0x65_0000,
        };
        let places = candidates(&regions, window, 0x1000, 0x40_1000);
        assert_eq!(places, [0x40_1000, 0x40_0000, 0x50_0000, 0x5f_f000]);
    }

    #[test]
    fn no_place_when_the_window_is_full() {
        let regions = [region(0x10_0000, 0x90_0000)];
        let window = Window {
            lo: 0x20_0000,
            hi: 0x80_0000,
        };
        assert!(candidates(&regions, window, 0x1000, 0x40_0000).is_empty());
    }
}
