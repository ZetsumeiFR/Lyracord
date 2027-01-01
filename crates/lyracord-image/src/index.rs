use std::num::NonZeroUsize;
use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::code::{self, Branch, ReferenceKind, Stub, Use};
use crate::image::{Function, Image};
use crate::layout::Address;
use crate::pointers::{matching, pair};

/// An instruction that refers to an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Reference {
    /// The address of the instruction. On arm64, of the one that completes the address.
    pub source: Address,
    pub kind: ReferenceKind,
    /// The slot the address is read from, unless the code names the address itself.
    pub slot: Option<Address>,
}

/// Functions per unit of work; a thread takes one unit after the other.
const UNIT: usize = 1024;

/// More threads than this wait for memory, not for the processor.
const MAX_THREADS: usize = 8;

/// All references in the code of an image, from one pass over it. Nothing is kept on disk.
pub struct Index<'image> {
    image: &'image Image,
    /// What each thread found: target and source, sorted.
    parts: Vec<Vec<u64>>,
}

impl<'image> Index<'image> {
    /// Reads the code on up to eight threads.
    pub fn new(image: &'image Image) -> Self {
        let available = thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
        Self::with_threads(
            image,
            available.min(const { NonZeroUsize::new(MAX_THREADS).unwrap() }),
        )
    }

    /// Reads the code on this many threads. One means the calling thread alone, for places where
    /// starting a thread is not allowed.
    pub fn with_threads(image: &'image Image, threads: NonZeroUsize) -> Self {
        let units = units(image);
        let next = AtomicUsize::new(0);
        let work = || collect(image, &units, &next);
        let parts = thread::scope(|scope| {
            // When the system refuses a thread, the others do its share.
            let helpers: Vec<_> = (1..threads.get())
                .map_while(|_| thread::Builder::new().spawn_scoped(scope, work).ok())
                .collect();
            let mut parts = vec![work()];
            for helper in helpers {
                match helper.join() {
                    Ok(part) => parts.push(part),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
            parts
        });
        Self { image, parts }
    }

    pub fn image(&self) -> &'image Image {
        self.image
    }

    /// How many references the code holds.
    pub fn reference_count(&self) -> usize {
        self.parts.iter().map(Vec::len).sum()
    }

    fn sources(&self, target: Address) -> impl Iterator<Item = Address> {
        let layout = self.image.layout();
        let target = layout.relative(target.0);
        self.parts
            .iter()
            .flat_map(move |part| target.into_iter().flat_map(|target| matching(part, target)))
            .map(|source| layout.absolute(source))
    }

    /// The code that refers to exactly this address, directly, by loading the whole of it from a
    /// slot, or through a linker stub. Calls and jumps are included.
    ///
    /// One candidate is not proof that there is no other. Not found are:
    /// - calls and jumps through a register, unless arm64 code loaded it just before;
    /// - on arm64, an address whose two halves are on different sides of a place where a branch
    ///   arrives;
    /// - an address that is copied as part of a larger value, such as a vector register;
    /// - an access to the second register's part of a pair, or to the middle of anything.
    ///
    /// Code outside every known function is read too. Where that is data in truth, a reference
    /// from it means nothing: check [`Image::function_at`] of the source.
    pub fn references_to(&self, target: Address) -> Vec<Reference> {
        let mut found = Vec::new();
        for source in self.sources(target) {
            let kind = match self.image.usage(source, target) {
                Some(Use::Address) => ReferenceKind::Address,
                Some(Use::Direct(branch)) => {
                    let callers = self.stub_callers(branch, source, Stub::Code(target.0));
                    found.extend(callers.map(|(source, branch)| Reference {
                        source,
                        kind: branch.into(),
                        slot: None,
                    }));
                    branch.into()
                }
                Some(Use::Write) => ReferenceKind::Write,
                Some(Use::Load | Use::Read) => ReferenceKind::Read,
                // On x86_64 the branch itself reads the slot; on arm64 a load before it did.
                Some(Use::Through(_)) if self.reads_slot_itself() => ReferenceKind::Read,
                Some(Use::Through(_)) | None => continue,
            };
            found.push(Reference {
                source,
                kind,
                slot: None,
            });
        }
        for slot in self.image.pointer_slots(target) {
            self.references_through(slot, &mut found);
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    fn reads_slot_itself(&self) -> bool {
        self.image.architecture() == crate::Architecture::X86_64
    }

    fn references_through(&self, slot: Address, found: &mut Vec<Reference>) {
        for source in self.sources(slot) {
            let mut add = |source, kind| {
                found.push(Reference {
                    source,
                    kind,
                    slot: Some(slot),
                })
            };
            match self.image.usage(source, slot) {
                Some(Use::Load) => add(source, ReferenceKind::Address),
                Some(Use::Through(branch)) => {
                    add(source, branch.into());
                    for (caller, branch) in self.stub_callers(branch, source, Stub::Slot(slot.0)) {
                        add(caller, branch.into());
                    }
                }
                Some(Use::Address | Use::Read | Use::Write | Use::Direct(_)) | None => {}
            }
        }
    }

    /// The code that calls a linker stub, given the branch that ends the stub and where it leads.
    fn stub_callers(
        &self,
        branch: Branch,
        end: Address,
        stub: Stub,
    ) -> impl Iterator<Item = (Address, Branch)> {
        let distances = match branch {
            Branch::Jump => code::stub_starts(self.image.architecture()),
            Branch::Call => &[],
        };
        distances
            .iter()
            .filter_map(move |distance| end.0.checked_sub(*distance).map(Address))
            .filter(move |start| self.image.stub(*start) == Some(stub))
            .flat_map(move |start| {
                self.sources(start).filter_map(move |caller| {
                    match self.image.usage(caller, start) {
                        Some(Use::Direct(branch)) => Some((caller, branch)),
                        _ => None,
                    }
                })
            })
    }

    /// Code that calls another library's function or jumps to it; see [`Image::import_slots`] for its
    /// name.
    pub fn calls_to_import(&self, name: &str) -> Vec<Reference> {
        let mut found = Vec::new();
        for slot in self.image.import_slots(name) {
            self.references_through(slot, &mut found);
        }
        found.retain(|found| matches!(found.kind, ReferenceKind::Call | ReferenceKind::Jump));
        found.sort_unstable();
        found.dedup();
        found
    }

    /// Code that calls a function or jumps to it from elsewhere.
    pub fn calls_to(&self, function: Address) -> Vec<Reference> {
        let mut found = self.references_to(function);
        found.retain(|found| matches!(found.kind, ReferenceKind::Call | ReferenceKind::Jump));
        found
    }
}

/// A range of code and the functions that start in it.
struct Unit<'image> {
    code: Range<u64>,
    functions: &'image [Function],
}

fn units(image: &Image) -> Vec<Unit<'_>> {
    let mut units = Vec::new();
    for region in image.code() {
        let functions = image.functions();
        let from = functions.partition_point(|function| function.start.0 < region.start);
        let to = functions.partition_point(|function| function.start.0 < region.end);
        let mut start = region.start;
        let mut chunks = functions[from..to].chunks(UNIT).peekable();
        if chunks.peek().is_none() {
            units.push(Unit {
                code: region.clone(),
                functions: &[],
            });
        }
        while let Some(functions) = chunks.next() {
            let end = chunks.peek().map_or(region.end, |next| next[0].start.0);
            units.push(Unit {
                code: start..end,
                functions,
            });
            start = end;
        }
    }
    units
}

fn collect(image: &Image, units: &[Unit<'_>], next: &AtomicUsize) -> Vec<u64> {
    let layout = image.layout();
    let mut found = Vec::new();
    let mut report = |source: u64, target: u64| {
        if let (Some(target), Some(source)) = (layout.relative(target), layout.relative(source)) {
            found.push(pair(target, source));
        }
    };
    while let Some(unit) = units.get(next.fetch_add(1, Ordering::Relaxed)) {
        // Each function and each gap starts anew, so that data inside the code, or padding,
        // cannot shift the instructions of the next function.
        let mut position = unit.code.start;
        for (index, function) in unit.functions.iter().enumerate() {
            let limit = unit
                .functions
                .get(index + 1)
                .map_or(unit.code.end, |next| next.start.0);
            image.scan(position..function.start.0, &mut report);
            position = function.end.0.min(limit);
            image.scan(function.start.0..position, &mut report);
        }
        image.scan(position..unit.code.end, &mut report);
    }
    found.sort_unstable();
    found.shrink_to_fit();
    found
}
