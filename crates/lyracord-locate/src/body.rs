//! All code of one function, wherever the compiler put it, and what is proven on every path through it.
//!
//! The state of the registers is followed from instruction to instruction. Where paths meet, only what holds
//! on all of them is left. Code that no path reaches, such as the landing pads of exceptions, and words behind a
//! table that could be entries start with nothing proven. The work for one function has a limit; beyond it nothing counts as
//! understood.

use std::collections::{BTreeMap, BTreeSet};

use lyracord_image::{Address, Function, Image, ReferenceKind};

use crate::Search;
use crate::code::{self, Control, Instruction};
use crate::jumps::{LONGEST_TABLE, users};
use crate::source::{Source, State, Table};

/// How much work one function may take, in instructions read.
const MOST_WORK: u64 = 1 << 21;

/// What a lookup in the index costs, in instructions read.
const LOOKUP: u64 = 16;

pub(crate) struct Body {
    /// The function itself, and the other pieces of code that it jumps into.
    pieces: Vec<Function>,
    /// Addresses that the code forms or that its tables lead to.
    leads: BTreeSet<Address>,
    /// Whether every computed jump has a source on the closed list of [`Source`].
    pub(crate) is_understood: bool,
    /// For each jump through a table, the places that it leads to: up to the first word that is no entry, or up to the
    /// highest index where the code checks it. A compiler makes no table with a gap.
    choices: BTreeMap<u64, BTreeSet<u64>>,
}

impl Body {
    pub(crate) fn new(search: &Search<'_>, function: Function) -> Self {
        Self::with_work(search, function, MOST_WORK)
    }

    fn with_work(search: &Search<'_>, function: Function, work: u64) -> Self {
        let mut reading = Reading::new(search, work);
        let is_understood = reading.run(function).is_some();
        let choices = reading.jumps.iter().filter_map(|(jump, from)| {
            let targets = reading.targets.get(&table_of(from)?)?;
            Some((*jump, targets.clone()))
        });
        let choices = choices.collect();
        let own = reading.own.iter().map(|piece| piece.code);
        Self {
            pieces: own.chain(reading.others).collect(),
            leads: reading.leads,
            is_understood,
            choices,
        }
    }

    pub(crate) fn owns(&self, code: Address) -> bool {
        self.pieces.iter().any(|piece| contains(*piece, code))
    }

    /// Where a jump through a table leads. `None` when that is not understood.
    pub(crate) fn choices(&self, jump: u64) -> Option<&BTreeSet<u64>> {
        self.choices.get(&jump).filter(|_| self.is_understood)
    }

    pub(crate) fn leads_to(&self, address: Address) -> bool {
        self.leads.contains(&address)
    }
}

fn contains(piece: Function, address: Address) -> bool {
    piece.start <= address && address < piece.end
}

/// A piece of code that belongs to the function.
struct Piece {
    code: Function,
    instructions: Vec<Instruction>,
    /// Which instructions a path has reached.
    is_reached: Vec<bool>,
    /// All instructions before this one are reached.
    all_reached: usize,
    /// The addresses that it can form.
    formed: Vec<u64>,
}

struct Reading<'search, 'image> {
    search: &'search Search<'image>,
    own: Vec<Piece>,
    /// Functions of their own that this one ends by jumping to.
    others: Vec<Function>,
    /// What is proven where a path arrives.
    states: BTreeMap<u64, State>,
    /// Places whose state has changed.
    pending: Vec<u64>,
    /// Each computed jump, where its target comes from, and what is proven there.
    jumps: BTreeMap<u64, (Source, State)>,
    /// Where the tables lead inside the function.
    targets: BTreeMap<Table, BTreeSet<u64>>,
    leads: BTreeSet<Address>,
    /// Whether something else than a copy happens between forming a target out of a table and the jump to
    /// it. Then the target can be kept somewhere and come back as a pointer from outside.
    keeps_target: bool,
    work: u64,
}

/// `None` as soon as something is not understood.
type Understood<T = ()> = Option<T>;

impl<'search, 'image> Reading<'search, 'image> {
    fn new(search: &'search Search<'image>, work: u64) -> Self {
        Self {
            search,
            own: Vec::new(),
            others: Vec::new(),
            states: BTreeMap::new(),
            pending: Vec::new(),
            jumps: BTreeMap::new(),
            targets: BTreeMap::new(),
            leads: BTreeSet::new(),
            keeps_target: false,
            work,
        }
    }

    fn image(&self) -> &'image Image {
        self.search.image()
    }

    fn spend(&mut self, work: u64) -> Understood {
        self.work = self.work.checked_sub(work)?;
        Some(())
    }

    fn run(&mut self, function: Function) -> Understood {
        self.add(function)?;
        let arguments = State::at_entry(code::arguments(self.image()));
        self.arrive(function.start.0, arguments)?;
        let mut read = BTreeSet::new();
        loop {
            while let Some(place) = self.pending.pop() {
                self.follow(place)?;
            }
            let tables: BTreeSet<_> = self.jumps.values().filter_map(table_of).collect();
            if let Some(table) = tables
                .iter()
                .find(|table| !self.targets.contains_key(table))
            {
                let targets = self.first_targets(*table)?;
                self.targets.insert(*table, targets);
                self.enter_tables()?;
            } else if let Some(place) = self.unreached() {
                self.arrive(place, State::UNKNOWN)?;
            } else if read.insert((tables.clone(), self.own.len())) {
                // Now all tables and all pieces are known, as far as the entries read so far lead. If
                // the rest of the tables adds some, this is done again. A word that is no entry can lead
                // to a landing pad, so nothing is proven there.
                for table in &tables {
                    if table.last.is_some() {
                        continue;
                    }
                    for target in self.all_targets(*table, &tables)? {
                        let is_entry = |known: &BTreeSet<u64>| known.contains(&target);
                        if !self.targets.get(table).is_some_and(is_entry) {
                            self.arrive(target, State::UNKNOWN)?;
                        }
                    }
                }
            } else {
                break;
            }
        }
        let is_outside = |(source, _): &(Source, State)| match source {
            Source::Outside => true,
            Source::Named(_) | Source::Table(_) => false,
        };
        let has_outside = self.jumps.values().any(is_outside);
        if has_outside && (self.keeps_target || self.has_labels()?) {
            return None;
        }
        Some(())
    }

    /// Takes a piece of code into the function.
    fn add(&mut self, code: Function) -> Understood {
        let instructions = code::read(self.image(), code)?;
        self.spend(instructions.len() as u64)?;
        let formed = code::formed(self.image(), code, &instructions, self.work)?;
        self.spend(formed.len() as u64)?;
        self.leads.extend(formed.iter().copied().map(Address));
        self.own.push(Piece {
            code,
            is_reached: vec![false; instructions.len()],
            all_reached: 0,
            formed,
            instructions,
        });
        Some(())
    }

    /// The instruction at an address in an own piece. `Some(None)` when the address is between two.
    fn place(&self, address: u64) -> Option<Option<(usize, usize)>> {
        let (piece, found) = self
            .own
            .iter()
            .enumerate()
            .find(|(_, piece)| contains(piece.code, Address(address)))?;
        let instructions = &found.instructions;
        let instruction =
            instructions.binary_search_by_key(&address, |instruction| instruction.address);
        Some(instruction.ok().map(|instruction| (piece, instruction)))
    }

    /// A path leads here with this state.
    fn arrive(&mut self, address: u64, state: State) -> Understood {
        if self.place(address).is_none() {
            let other = self.image().function_at(Address(address))?;
            if self.is_called(other)? {
                // What others call by name is a function of its own, and where it goes is its business.
                if !self.others.contains(&other) {
                    self.others.push(other);
                }
                return Some(());
            }
            self.add(other)?;
        }
        let (piece, instruction) = self.place(address)??;
        let known = self.states.get(&address);
        let joined = known.map_or(state, |known| known.or(&state));
        if known == Some(&joined) {
            return Some(());
        }
        if known.is_none() && self.own[piece].is_reached[instruction] {
            // A path went through here before and has to bring its state again.
            let before = self.states.range(..address).next_back();
            self.pending.extend(before.map(|(place, _)| *place));
        }
        self.states.insert(address, joined);
        self.pending.push(address);
        Some(())
    }

    /// Follows the code from a place to the next one where a path arrives.
    fn follow(&mut self, place: u64) -> Understood {
        let mut state = *self.states.get(&place)?;
        let (piece, first) = self.place(place)??;
        for index in first.. {
            let Some(instruction) = self.own[piece].instructions.get(index).copied() else {
                break;
            };
            if index != first && self.states.contains_key(&instruction.address) {
                return self.arrive(instruction.address, state);
            }
            self.spend(1)?;
            self.own[piece].is_reached[index] = true;
            let goes_on = self.leave(instruction, &state)?;
            self.keeps_target |= state.holds_target() && !instruction.hands_target_on();
            state = state.after_instruction(&instruction);
            if let Control::Branch { condition, .. } = instruction.control {
                state = state.behind(condition, false);
            }
            match goes_on {
                GoesOn::Yes => {}
                GoesOn::OnlyInside if index + 1 < self.own[piece].instructions.len() => {}
                GoesOn::No | GoesOn::OnlyInside => return Some(()),
            }
            if index + 1 == self.own[piece].instructions.len() {
                return self.arrive(instruction.next, state);
            }
        }
        Some(())
    }

    /// Where an instruction leads besides the next one.
    fn leave(&mut self, instruction: Instruction, state: &State) -> Understood<GoesOn> {
        let target = match instruction.control {
            Control::Next => return Some(GoesOn::Yes),
            Control::Call => return Some(GoesOn::OnlyInside),
            Control::Return | Control::Stop => return Some(GoesOn::No),
            Control::Jump(target) => {
                self.jump(instruction, target, state)?;
                return Some(GoesOn::No);
            }
            Control::Branch { target, condition } => {
                self.jump(instruction, target, &state.behind(condition, true))?;
                return Some(GoesOn::Yes);
            }
            Control::JumpToRegister(register) => state.get(register),
            Control::JumpThrough(load) => state.load(&load),
            Control::Unknown => return None,
        };
        let source = Source::of(target)?;
        self.jumps
            .insert(instruction.address, (source, state.without_target()));
        self.enter(source, &state.without_target())?;
        Some(GoesOn::No)
    }

    /// Goes on where a jump by name leads. In no function is only a stub of the linker, which goes on to a
    /// function that is too far away or to another library.
    fn jump(&mut self, instruction: Instruction, target: u64, state: &State) -> Understood {
        if self.image().function_at(Address(target)).is_some() {
            return self.arrive(target, *state);
        }
        let calls = self.image().calls_from(Address(instruction.address));
        self.spend(calls.len() as u64)?;
        let stub = calls.iter().find(|call| {
            call.source.0 == instruction.address && call.target != Some(Address(target))
        })?;
        match stub.target {
            Some(behind) => self.arrive(behind.0, *state),
            None => Some(()),
        }
    }

    /// Goes on where a computed jump leads, as far as its table has been read.
    fn enter(&mut self, source: Source, state: &State) -> Understood {
        match source {
            Source::Named(target) => self.arrive(target, *state),
            Source::Table(table) => {
                let targets = self.targets.get(&table).cloned().unwrap_or_default();
                self.spend(targets.len() as u64)?;
                targets
                    .into_iter()
                    .try_for_each(|target| self.arrive(target, *state))
            }
            Source::Outside => Some(()),
        }
    }

    fn unreached(&mut self) -> Option<u64> {
        self.own.iter_mut().find_map(|piece| {
            let rest = &piece.is_reached[piece.all_reached..];
            let reached = rest.iter().take_while(|is_reached| **is_reached).count();
            piece.all_reached += reached;
            let first = piece.instructions.get(piece.all_reached)?;
            Some(first.address)
        })
    }

    fn enter_tables(&mut self) -> Understood {
        let jumps: Vec<_> = self.jumps.values().copied().collect();
        jumps
            .into_iter()
            .try_for_each(|(source, state)| self.enter(source, &state))
    }

    /// The targets of the entries at the start of a table: up to the first word that is none, or that any code
    /// uses. There can be more.
    fn first_targets(&mut self, table: Table) -> Understood<BTreeSet<u64>> {
        // A table that other code uses too is no jump table of this function.
        if self.is_used_by_others(table.start)? {
            return None;
        }
        if let Some(last) = table.last {
            return self.counted_targets(table, last);
        }
        let mut targets = BTreeSet::new();
        for entry in table.words(Direction::Up) {
            self.spend(LOOKUP)?;
            let is_first = entry == table.start;
            if !is_first && users(self.search.index(), entry).next().is_some() {
                break;
            }
            match self.word(table, entry)? {
                Word::Entry(target) => {
                    targets.insert(target);
                }
                Word::Function => {}
                Word::Undecided => return None,
                // Then the index does not count from here, or this is no table.
                Word::Other | Word::Absent if is_first => return None,
                Word::Other | Word::Absent => break,
            }
        }
        Some(targets)
    }

    /// The targets of a table whose highest index is proven.
    fn counted_targets(&mut self, table: Table, last: u64) -> Understood<BTreeSet<u64>> {
        let count = usize::try_from(last.checked_add(1)?).ok()?;
        let mut targets = BTreeSet::new();
        let mut read = 0;
        for entry in table.words(Direction::Up).take(count) {
            read += 1;
            self.spend(LOOKUP)?;
            match self.word(table, entry)? {
                Word::Entry(target) => {
                    targets.insert(target);
                }
                Word::Function | Word::Other => {}
                Word::Undecided | Word::Absent => return None,
            }
        }
        (read == count).then_some(targets)
    }

    /// Every place in the function that a word of a table can lead to when no check proves how long it is: from
    /// the start in both directions, over words that are no entries, up to where the table provably ends. So
    /// neither an index that starts elsewhere nor an entry that marks an error hides another one.
    fn all_targets(&mut self, table: Table, tables: &BTreeSet<Table>) -> Understood<BTreeSet<u64>> {
        let mut targets = BTreeSet::new();
        for direction in [Direction::Up, Direction::Down] {
            let mut has_ended = false;
            for entry in table.words(direction) {
                has_ended = self.is_other_table(entry, table, tables)?;
                if has_ended {
                    if entry == table.start {
                        // Two kinds of distances in one place.
                        return None;
                    }
                    break;
                }
                let word = self.word(table, entry)?;
                let is_used = self.is_used_by_others(entry)?;
                match word {
                    Word::Absent => has_ended = true,
                    // A use by other code does not end the table: the function can have given the place away, and
                    // a compiler also forms the address before a list, as for `list[i - 1]`.
                    Word::Entry(_) | Word::Function | Word::Undecided if is_used => return None,
                    Word::Entry(target) => {
                        targets.insert(target);
                    }
                    Word::Function | Word::Undecided => {}
                    // A switch has nothing but cases, so this is other data. Labels in C can have a mark here.
                    Word::Other => has_ended = is_used && table.is_of_switch(),
                }
                if has_ended {
                    break;
                }
            }
            if !has_ended {
                return None;
            }
        }
        Some(targets)
    }

    /// Whether another table of distances starts at an address: some code jumps through it, and counts from
    /// somewhere else. Any other use of the address proves nothing.
    fn is_other_table(
        &mut self,
        address: u64,
        table: Table,
        tables: &BTreeSet<Table>,
    ) -> Understood<bool> {
        let is_other = |other: &Table| other.start == address && other.base != table.base;
        if tables.iter().any(is_other) {
            return Some(true);
        }
        self.spend(LOOKUP)?;
        let users: Vec<_> = users(self.search.index(), address).collect();
        for user in users {
            let function = self.image().function_at(user)?;
            let instructions = code::read(self.image(), function)?;
            self.spend(instructions.len() as u64)?;
            if tables_near(&instructions, user.0).any(|other| is_other(&other)) {
                return Some(true);
            }
        }
        Some(false)
    }

    /// Whether some code calls the function by name.
    fn is_called(&mut self, function: Function) -> Understood<bool> {
        let ways = self.search.index().references_to(function.start);
        self.spend(LOOKUP + ways.len() as u64)?;
        Some(ways.iter().any(|way| way.kind == ReferenceKind::Call))
    }

    fn is_used_by_others(&mut self, address: u64) -> Understood<bool> {
        self.spend(LOOKUP)?;
        let mut users = users(self.search.index(), address);
        Some(users.any(|user| !self.own.iter().any(|piece| contains(piece.code, user))))
    }

    /// Reads one word of a table, and notes where it leads.
    fn word(&mut self, table: Table, word: u64) -> Understood<Word> {
        let Some(bytes) = self.image().bytes(Address(word), table.size.into()) else {
            return Some(Word::Absent);
        };
        let target = Address(table.target(bytes)?);
        self.leads.insert(target);
        match self.place(target.0) {
            // Between two instructions is no target of this code.
            Some(None) => return Some(Word::Other),
            Some(Some(_)) => return Some(Word::Entry(target.0)),
            None => {}
        }
        let Some(other) = self.image().function_at(target) else {
            // A case that never happens can lead right behind the last instruction.
            let is_behind = self.own.iter().any(|piece| piece.code.end == target);
            return Some(if is_behind {
                Word::Function
            } else {
                Word::Other
            });
        };
        // What others call by name is no piece of this function.
        if self.is_called(other)? {
            let is_start = other.start == target;
            return Some(if is_start {
                Word::Function
            } else {
                Word::Other
            });
        }
        let instructions = code::read(self.image(), other)?;
        self.spend(instructions.len() as u64)?;
        if instructions
            .binary_search_by_key(&target.0, |instruction| instruction.address)
            .is_err()
        {
            return Some(Word::Other);
        }
        if self.image().pointer_slots(other.start).is_empty() {
            return Some(Word::Entry(target.0));
        }
        // A pointer names it too, so it can be a cold part as well as any function that a word which is no
        // entry leads to. Its jumps back by name are found either way, a computed one would not be.
        if !self.others.contains(&other) {
            self.others.push(other);
        }
        let has_computed_jump = instructions.iter().any(Instruction::is_computed_jump);
        Some(if has_computed_jump {
            Word::Undecided
        } else {
            Word::Function
        })
    }

    /// Whether the code forms an address in itself, or data holds a pointer into it. Then a pointer from
    /// outside can be such a label.
    fn has_labels(&mut self) -> Understood<bool> {
        for piece in 0..self.own.len() {
            let Function { start, end } = self.own[piece].code;
            self.spend(end.0 - start.0)?;
            let mut formed = self.own[piece].formed.iter();
            let forms_one = formed.any(|formed| self.place(*formed).is_some());
            let has_pointer = (start.0 + 1..end.0)
                .any(|label| !self.image().pointer_slots(Address(label)).is_empty());
            if forms_one || has_pointer {
                return Some(true);
            }
        }
        Some(false)
    }
}

#[derive(Clone, Copy)]
enum Direction {
    Up,
    Down,
}

/// What is at a place in a table.
enum Word {
    /// It leads to an instruction of the function, so it can be an entry.
    Entry(u64),
    /// It leads to another function, which this one can end with.
    Function,
    /// The same, but that function jumps to somewhere that is not followed.
    Undecided,
    Other,
    /// The image has nothing there.
    Absent,
}

impl Table {
    /// The places of the longest table that starts here, or that ends here, in order.
    fn words(self, direction: Direction) -> impl Iterator<Item = u64> {
        (0..LONGEST_TABLE / u64::from(self.size))
            .map(move |index| index * u64::from(self.size))
            .map_while(move |distance| match direction {
                Direction::Up => self.start.checked_add(distance),
                Direction::Down => self.start.checked_sub(distance),
            })
    }

    /// Whether only a compiler can have made it, for a switch. C has no constant for the distance from a table
    /// to a label, and none for a part of a distance between labels.
    fn is_of_switch(self) -> bool {
        self.base == self.start || self.size < 4
    }

    fn target(self, word: &[u8]) -> Option<u64> {
        Some(match *word {
            [a, b, c, d] => {
                let distance = i32::from_le_bytes([a, b, c, d]);
                self.base.wrapping_add_signed(distance.into())
            }
            [a, b] => self
                .base
                .wrapping_add(4 * u64::from(u16::from_le_bytes([a, b]))),
            [a] => self.base.wrapping_add(4 * u64::from(a)),
            _ => return None,
        })
    }
}

/// Whether the next instruction follows.
enum GoesOn {
    Yes,
    /// Behind a call that is the last instruction, nothing does.
    OnlyInside,
    No,
}

/// The tables that the code around an instruction jumps through, whatever happened before.
fn tables_near(instructions: &[Instruction], address: u64) -> impl Iterator<Item = Table> {
    const BEFORE: usize = 16;
    const LENGTH: usize = 64;
    let place = instructions.partition_point(|instruction| instruction.address < address);
    let mut state = State::UNKNOWN;
    instructions
        .iter()
        .skip(place.saturating_sub(BEFORE))
        .take(LENGTH)
        .filter_map(move |instruction| {
            let (table, goes_on) = match instruction.control {
                Control::Next | Control::Call => (None, true),
                Control::Branch { condition, .. } => {
                    state = state.behind(condition, false);
                    (None, true)
                }
                Control::JumpToRegister(register) => match Source::of(state.get(register)) {
                    Some(Source::Table(table)) => (Some(table), false),
                    Some(Source::Named(_) | Source::Outside) | None => (None, false),
                },
                Control::Jump(_)
                | Control::JumpThrough(_)
                | Control::Return
                | Control::Stop
                | Control::Unknown => (None, false),
            };
            state = if goes_on {
                state.after_instruction(instruction)
            } else {
                State::UNKNOWN
            };
            table
        })
}

fn table_of((source, _): &(Source, State)) -> Option<Table> {
    match source {
        Source::Table(table) => Some(*table),
        Source::Named(_) | Source::Outside => None,
    }
}

/// Whether an address is between the first function and the last one.
pub(crate) fn is_in_code(image: &Image, address: Address) -> bool {
    match image.functions() {
        [first, .., last] => first.start <= address && address < last.end,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_without_an_end_is_not_understood() {
        let program = std::env::current_exe().expect("this program has a file");
        let image = Image::open(program).expect("this program is a valid image");
        let search = Search::new(&image);
        let is_understood =
            |function: &Function, work| Body::with_work(&search, *function, work).is_understood;
        let mut large = image
            .functions()
            .iter()
            .filter(|function| function.end.0 - function.start.0 > 400);
        let function = large
            .find(|function| is_understood(function, MOST_WORK))
            .expect("one in the standard library");
        assert!(!is_understood(function, 100));
        // An instruction takes less than a microsecond, so no function can hold up a start for seconds.
        const { assert!(MOST_WORK < 1 << 22) };
    }
}
