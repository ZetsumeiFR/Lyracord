//! Ways into a function that a hook at its entry would break.

use std::ops::Range;

use lyracord_image::{Address, Function, Image, Index, ReferenceKind};

use crate::Search;
use crate::body::{Body, is_in_code};

/// A hook replaces no byte at or behind this offset: a landing pad of four bytes and a jump of
/// five on x86_64, less on arm64.
const REPLACED: u64 = 9;

/// The size of the largest jump table that is looked for: 65536 entries.
pub(crate) const LONGEST_TABLE: u64 = 1 << 18;

/// The addresses in the first nine bytes of a function that something leads to in another way than by
/// a call and the flow from the entry.
///
/// # The rule
///
/// A hook is safe when control can reach the replaced bytes only by entering the function. An address
/// gets into the program counter in few ways, so these are all ways back into the first bytes:
///
/// 1. **An instruction names it**, in a call or a jump.
///    - From other code: listed. The entry is what callers name, so it is listed only for a jump from
///      another piece of the same function (6).
///    - From inside the function: *not listed*, because the hook engine reads the function itself and
///      refuses such a jump. A `Ready` site can still be refused there.
/// 2. **Code forms the address**, or **the loader stores it**, and a computed jump uses it later.
///    Listed wherever it happens, except for the entry, whose address is also how functions are called:
///    that is listed when the function itself forms it.
/// 3. **A table of 32-bit distances from the table.** Listed for any code that uses the table, and for
///    the entry when the function itself uses it.
/// 4. **A table of distances from another address**, on arm64 of 8, 16 or 32 bits. Listed for the
///    function's own tables, which are read to their proven end, see below.
/// 5. **A table of whole addresses**, such as labels as values in C. The second byte and later ones are
///    listed by (2). A jump through such a table is not understood (7), because how the entries lie in it is up
///    to the program: they can be parts of structures, or count from 1.
/// 6. **Another piece of the function jumps back.** A compiler moves rarely used code elsewhere. A piece
///    belongs to the function when the function jumps into it, by name or through a table, and so on
///    from piece to piece until one is called by name by others too.
/// 7. **A computed jump of the function that is not understood.** It could lead anywhere, so the entry is
///    listed.
///
/// # What is understood
///
/// Only a computed jump whose target comes from the closed list: an address that the code forms for it, one
/// table of distances, or a pointer from outside, such as an import or the method of an object. The list
/// and what has to be proven for each element stand in `source.rs`, at `Source`. Proven means on every path that
/// leads to the jump, by instructions that are known. Everything else is not understood: another calculation,
/// an unknown instruction on the way, a value that was saved on the stack, that a call gave back, or that
/// differs between two paths. So is a function that takes too much work to read.
///
/// # Where a table ends
///
/// A table that seems shorter than it is hides entries. So its end has to be proven too, for all kinds of
/// tables in the same way:
///
/// - **The index is checked** on every path to the jump: compared with a number without a sign, or cut to its
///   lowest bits. Then exactly these entries are read.
/// - **Another table starts there**: some code jumps through this address and counts from somewhere else.
///   Without a check, as for a value that has no other cases, the table is read from its start in both
///   directions up to such places, over words that are no entries.
/// - **Other data stands there**, only for switches: a word that is no case, at an address that other code
///   uses. Switches are the tables that count from their own start, and those with entries of 8 or 16 bits. C
///   has no constant for such distances, so only a compiler makes them, and it puts nothing but cases in.
///   Distances between labels can be written in C, with marks between them, and such a word ends nothing.
///
/// That other code uses the address of an entry is no end. The function can have given away a place in the
/// middle. This holds for switches too, although nobody can name their table: for `list[i - 1]` in a loop gcc
/// forms the address before `list`, which is the last entry of a switch right in front of it. A jump through
/// a table with such an entry and without a check is not understood.
///
/// # Pointers from outside
///
/// A pointer from outside is none of the function's own labels, because such a function may not form an
/// address in itself, no data may point into it, and a target out of a table may go nowhere but into its jump.
///
/// What the search cannot decide is listed, on the safe side. That can hit a function that hands its own
/// address on, that ends by calling itself through a slot or a function from a list, that is in a table
/// of functions it uses itself, or that ends by jumping to one that does the same back.
///
/// # What is not covered
///
/// The rule relies on how compilers write code. Not seen are:
///
/// - code of other libraries, and code made while the program runs;
/// - a program that changes one of its tables of distances, or the address it returns to;
/// - a called function that does not keep the registers it has to keep;
/// - a target that is calculated from a table in an unknown way and then saved in an object, in a function that
///   forms no address in itself;
/// - a pointer from outside that is a label of the function after all, in two forms: data that the function
///   reaches through an object holds its entry as a label, which looks like a pointer to the function; or the
///   function stores the address of a cold part that it reaches only through an object, and that jumps back by
///   name;
/// - a cold part that only a table leads to and that a pointer names as well: its jumps back by name are seen,
///   and a computed one only if the table's entries lead there without a gap;
/// - code outside every known function that comes back to the entry, or other functions that jump into the
///   middle of this one;
/// - on arm64, an address formed by *other* code whose two halves are on different sides of a place where
///   a branch arrives. In the function itself both halves are matched in every way;
/// - tables of other code that count from something else than their own start, that have more than
///   65536 entries, or that are not aligned to four bytes, and their entries behind one whose address some code
///   uses.
///
/// Landing pads for exceptions are entered by the system. Nothing is taken as proven there, and they come back
/// into the function by name, which is (1) and (6).
///
/// Every address returned is inside the function, so it is code; the bytes of the next function are
/// not reported for one that ends before the ninth byte.
pub fn outside_jumps(search: &Search<'_>, function: Function) -> Vec<Address> {
    let ways = all_ways_in(search, &[function]).pop();
    ways.map_or_else(Vec::new, |ways| ways.addresses)
}

/// The ways into one function.
pub(crate) struct Ways {
    /// As [`outside_jumps`] gives them.
    pub(crate) addresses: Vec<Address>,
    /// Whether the targets of all computed jumps of the function are known.
    pub(crate) is_understood: bool,
}

/// The same for several functions, with one pass over the image.
pub(crate) fn all_ways_in(search: &Search<'_>, functions: &[Function]) -> Vec<Ways> {
    let entries: Vec<_> = functions
        .iter()
        .map(|function| Entry {
            function: *function,
            body: Body::new(search, *function),
        })
        .collect();
    let mut found: Vec<_> = entries.iter().map(|entry| entry.named(search)).collect();
    if !entries.is_empty() {
        search_tables(search, &entries, &mut found);
    }
    entries
        .iter()
        .zip(found)
        .map(|(entry, mut addresses)| {
            let is_understood = entry.body.is_understood;
            if !is_understood {
                addresses.push(entry.function.start);
            }
            addresses.sort_unstable();
            addresses.dedup();
            Ways {
                addresses,
                is_understood,
            }
        })
        .collect()
}

/// The same addresses in the running process, as the hook engine wants them. `None` for an image
/// that was read from a file, also when there is nothing to convert, and for an address outside the
/// image.
pub fn absolute_addresses(image: &Image, addresses: &[Address]) -> Option<Vec<usize>> {
    image.memory_address(image.functions().first()?.start)?;
    addresses
        .iter()
        .map(|address| usize::try_from(image.memory_address(*address)?.0).ok())
        .collect()
}

/// Whether nothing calls the function or takes its address, so that it is entered by jumps or not
/// at all. This is how a separate cold part of another function looks, but also a function that others
/// only end with, and one that only another library calls. Such a function has to be looked at before
/// it is hooked: a cold part is not entered like a function.
pub fn is_never_called(search: &Search<'_>, function: Function) -> bool {
    let is_called = || {
        let ways = search.index().references_to(function.start);
        ways.iter().any(|way| match way.kind {
            ReferenceKind::Address | ReferenceKind::Call => true,
            ReferenceKind::Jump | ReferenceKind::Read | ReferenceKind::Write => false,
        })
    };
    search.image().pointer_slots(function.start).is_empty() && !is_called()
}

/// A function that is to be hooked.
struct Entry {
    function: Function,
    body: Body,
}

impl Entry {
    /// The bytes a hook may replace.
    fn replaced(&self) -> Range<u64> {
        let Function { start, end } = self.function;
        start.0..end.0.min(start.0 + REPLACED)
    }

    /// Whether the function takes the address of a table.
    fn uses(&self, index: &Index<'_>, table: u64) -> bool {
        users(index, table).any(|user| self.body.owns(user))
    }

    /// The replaced bytes that code or a pointer names.
    fn named(&self, search: &Search<'_>) -> Vec<Address> {
        let start = self.function.start;
        let is_way_in = |address: &Address| {
            if self.body.leads_to(*address) {
                return true;
            }
            let ways = search.index().references_to(*address);
            if *address == start {
                return ways.iter().any(|way| match way.kind {
                    ReferenceKind::Address | ReferenceKind::Jump => self.body.owns(way.source),
                    ReferenceKind::Call | ReferenceKind::Read | ReferenceKind::Write => false,
                });
            }
            !search.image().pointer_slots(*address).is_empty()
                || ways.iter().any(|way| match way.kind {
                    ReferenceKind::Address | ReferenceKind::Call | ReferenceKind::Jump => true,
                    ReferenceKind::Read | ReferenceKind::Write => false,
                })
        };
        self.replaced().map(Address).filter(is_way_in).collect()
    }
}

/// Adds the targets of jump tables. A table holds the distance from its own start to each target, and
/// some code takes its address.
fn search_tables(search: &Search<'_>, entries: &[Entry], found: &mut [Vec<Address>]) {
    let near = Near::new(entries);
    for (start, bytes) in search.stored() {
        let skipped = start.0.wrapping_neg() % 4;
        let Some(aligned) = usize::try_from(skipped)
            .ok()
            .and_then(|skip| bytes.get(skip..))
        else {
            continue;
        };
        for (position, word) in (start.0 + skipped..)
            .step_by(4)
            .zip(aligned.as_chunks::<4>().0)
        {
            // If a word is an entry that leads to a target, its table starts this far before it.
            let reached = position.wrapping_add_signed(i64::from(i32::from_le_bytes(*word)));
            if !near.holds(reached) {
                continue;
            }
            for (entry, found) in entries.iter().zip(&mut *found) {
                for target in entry.replaced() {
                    let distance = reached.wrapping_sub(target);
                    if distance < LONGEST_TABLE
                        && distance.is_multiple_of(4)
                        && let Some(table) = position.checked_sub(distance)
                        && is_table(search, table, distance)
                        && (target != entry.function.start.0 || entry.uses(search.index(), table))
                    {
                        found.push(Address(target));
                    }
                }
            }
        }
    }
}

/// Tells quickly that a word belongs to none of the functions. Images are smaller than 4 GiB, so the
/// low half of an address is enough.
struct Near([u64; 1 << 10]);

impl Near {
    /// Addresses are told apart in steps of 64 KiB.
    const STEP: u32 = 16;

    fn new(entries: &[Entry]) -> Self {
        let mut near = Self([0; 1 << 10]);
        for entry in entries {
            let start = entry.function.start.0;
            for step in start >> Self::STEP..=(start + LONGEST_TABLE + REPLACED) >> Self::STEP {
                let (word, bit) = Self::place(step << Self::STEP);
                near.0[word] |= bit;
            }
        }
        near
    }

    fn holds(&self, address: u64) -> bool {
        let (word, bit) = Self::place(address);
        self.0[word] & bit != 0
    }

    fn place(address: u64) -> (usize, u64) {
        let step = address as u32 >> Self::STEP;
        ((step >> 6) as usize, 1 << (step & 63))
    }
}

/// The code that takes the address of a table.
pub(crate) fn users(index: &Index<'_>, table: u64) -> impl Iterator<Item = Address> {
    index
        .references_to(Address(table))
        .into_iter()
        .filter(|user| user.kind == ReferenceKind::Address)
        .map(|user| user.source)
        .filter(|source| index.image().function_at(*source).is_some())
}

/// Whether a function takes this address, as it does with the start of a table.
fn takes_address(index: &Index<'_>, address: u64) -> bool {
    users(index, address).next().is_some()
}

/// Whether a table starts at this address and has an entry this far from its start. A table starts
/// where a function takes its address and ends where the next one starts, or before the first entry
/// that does not lead to code.
fn is_table(search: &Search<'_>, table: u64, length: u64) -> bool {
    let image = search.image();
    let is_start = |address| takes_address(search.index(), address);
    let leads_to_code = |entry: u64| {
        let word = image.bytes(Address(entry), 4);
        word.and_then(|word| word.first_chunk())
            .is_some_and(|word| {
                let target = table.wrapping_add_signed(i64::from(i32::from_le_bytes(*word)));
                is_in_code(image, Address(target))
            })
    };
    is_start(table)
        && (0..=length).step_by(4).all(|distance| {
            let entry = table + distance;
            leads_to_code(entry) && (distance == 0 || !is_start(entry))
        })
}
