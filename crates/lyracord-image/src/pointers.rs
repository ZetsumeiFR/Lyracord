//! The slots of an image that hold a pointer into the same image.

use crate::bytes::u64_at;
use crate::error::{Error, Result};
use crate::layout::{Layout, MemoryAddress, without_tag};

/// Two 32-bit distances from the image base in one word, so that sorting orders by the first.
pub(crate) fn pair(first: u32, second: u32) -> u64 {
    u64::from(first) << 32 | u64::from(second)
}

pub(crate) fn first(pair: u64) -> u32 {
    (pair >> 32) as u32
}

pub(crate) fn second(pair: u64) -> u32 {
    pair as u32
}

/// The second halves of all pairs with this first half, in a sorted list.
pub(crate) fn matching(pairs: &[u64], wanted: u32) -> impl Iterator<Item = u32> {
    let start = pairs.partition_point(|pair| first(*pair) < wanted);
    pairs[start..]
        .iter()
        .take_while(move |pair| first(**pair) == wanted)
        .map(|pair| second(*pair))
}

pub(crate) struct Pointers {
    by_slot: Vec<u64>,
    by_target: Vec<u64>,
    /// Where the name of another library's symbol is, and the slot for its address.
    imports: Vec<u64>,
}

impl Pointers {
    pub(crate) fn slots_of(&self, target: u32) -> impl Iterator<Item = u32> {
        matching(&self.by_target, target)
    }

    pub(crate) fn target_of(&self, slot: u32) -> Option<u32> {
        matching(&self.by_slot, slot).next()
    }

    /// Name and slot of each import.
    pub(crate) fn imports(&self) -> impl Iterator<Item = (u32, u32)> {
        self.imports
            .iter()
            .map(|pair| (first(*pair), second(*pair)))
    }

    /// Slot and target, in the order of the slots.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (u32, u32)> {
        self.by_slot
            .iter()
            .map(|pair| (first(*pair), second(*pair)))
    }
}

/// Collects slots while a format is read, and stops a file that declares more than it can hold.
pub(crate) struct Collector<'layout> {
    layout: &'layout Layout,
    by_slot: Vec<u64>,
    imports: Vec<u64>,
    remaining: u64,
}

impl<'layout> Collector<'layout> {
    pub(crate) fn new(layout: &'layout Layout) -> Self {
        let stored: u64 = layout.contents().map(|(_, bytes)| bytes.len() as u64).sum();
        Self {
            layout,
            by_slot: Vec::new(),
            imports: Vec::new(),
            remaining: stored / 4,
        }
    }

    /// Counts one relocated slot, whether or not it points into the image.
    pub(crate) fn visit(&mut self, slot: u64) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or(Error::Malformed("number of relocations"))?;
        if self.layout.is_loaded(slot) {
            Ok(())
        } else {
            Err(Error::Malformed("relocation outside the image"))
        }
    }

    /// Records a slot and the target the file gives it. In a process, what the slot holds now
    /// counts instead. A target outside the image is another library's or the end of a section.
    pub(crate) fn insert(&mut self, slot: u64, declared: u64) {
        let Some(bytes) = self.layout.bytes(slot, 8) else {
            return;
        };
        let target = if self.layout.is_process() {
            u64_at(bytes, 0)
                .and_then(|pointer| self.layout.address_of_memory(MemoryAddress(pointer)))
                .map(|address| address.0)
        } else {
            Some(without_tag(declared)).filter(|target| self.layout.is_loaded(*target))
        };
        if let (Some(slot), Some(target)) = (
            self.layout.relative(slot),
            target.and_then(|target| self.layout.relative(target)),
        ) {
            self.by_slot.push(pair(slot, target));
        }
    }

    /// Records a slot for another library's symbol, whose name is at an address of the image.
    pub(crate) fn import(&mut self, slot: u64, name: u64) {
        if let (Some(slot), Some(name)) = (self.layout.relative(slot), self.layout.relative(name)) {
            self.imports.push(pair(name, slot));
        }
    }

    pub(crate) fn finish(mut self) -> Pointers {
        self.imports.sort_unstable();
        self.imports.dedup();
        self.by_slot.sort_unstable();
        self.by_slot.dedup();
        self.by_slot.shrink_to_fit();
        let mut by_target: Vec<_> = self
            .by_slot
            .iter()
            .map(|entry| pair(second(*entry), first(*entry)))
            .collect();
        by_target.sort_unstable();
        Pointers {
            by_slot: self.by_slot,
            by_target,
            imports: self.imports,
        }
    }
}
