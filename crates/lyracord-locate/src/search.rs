use std::cell::{OnceCell, RefCell};
use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::rc::Rc;

use lyracord_image::{Address, FileOffset, Image, Index, PointerCoverage};

use crate::trace::{Found, Trace};

/// Linkers leave at most one memory page of the largest size between two segments of a file.
const LARGEST_GAP: u64 = 2 << 20;

/// An image and what is computed from it once, when the first locator needs it.
pub struct Search<'image> {
    image: &'image Image,
    threads: Option<NonZeroUsize>,
    pub(crate) coverage: PointerCoverage,
    index: OnceCell<Index<'image>>,
    stored: OnceCell<Vec<(Address, &'image [u8])>>,
    /// Functions that were followed, and what they showed of their arguments.
    pub(crate) traces: RefCell<HashMap<Address, Rc<Trace>>>,
    pub(crate) arguments: RefCell<HashMap<Address, Found>>,
}

impl<'image> Search<'image> {
    /// Reads the code on several threads.
    pub fn new(image: &'image Image) -> Self {
        Self {
            image,
            threads: None,
            coverage: image.pointer_coverage(),
            index: OnceCell::new(),
            stored: OnceCell::new(),
            traces: RefCell::default(),
            arguments: RefCell::default(),
        }
    }

    /// Reads the code on this many threads. One means the calling thread alone, for places where
    /// starting a thread is not allowed.
    pub fn with_threads(image: &'image Image, threads: NonZeroUsize) -> Self {
        Self {
            threads: Some(threads),
            ..Self::new(image)
        }
    }

    pub fn image(&self) -> &'image Image {
        self.image
    }

    /// The index that all locators share.
    pub fn index(&self) -> &Index<'image> {
        self.index.get_or_init(|| match self.threads {
            None => Index::new(self.image),
            Some(threads) => Index::with_threads(self.image, threads),
        })
    }

    /// Everything the image stores, in the order of the file.
    pub(crate) fn stored(&self) -> &[(Address, &'image [u8])] {
        self.stored.get_or_init(|| stored(self.image))
    }
}

fn stored(image: &Image) -> Vec<(Address, &[u8])> {
    let mut found = Vec::new();
    let (mut offset, mut gap) = (0, 0);
    while gap <= LARGEST_GAP {
        let start = image.address_of_offset(FileOffset(offset));
        match start.and_then(|start| Some((start, rest_of_segment(image, start)?))) {
            Some((start, bytes)) => {
                found.push((start, bytes));
                offset += bytes.len() as u64;
                gap = 0;
            }
            None => {
                offset += 1;
                gap += 1;
            }
        }
    }
    found
}

/// The most bytes the image gives from an address.
fn rest_of_segment(image: &Image, start: Address) -> Option<&[u8]> {
    let mut longest = image.bytes(start, 1)?;
    let mut step = 1;
    while let Some(longer) = image.bytes(start, longest.len() + step) {
        longest = longer;
        step *= 2;
    }
    while step > 0 {
        if let Some(longer) = image.bytes(start, longest.len() + step) {
            longest = longer;
        }
        step /= 2;
    }
    Some(longest)
}
