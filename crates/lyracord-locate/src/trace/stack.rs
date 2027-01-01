//! What a function keeps on its stack, and who else can get there.

use std::collections::BTreeMap;

use super::value::{Book, Names, Value};

/// What the function has put on the stack, by the distance from where it began. A place that is not listed holds
/// nothing that was put there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Stack {
    places: BTreeMap<i64, (u32, Value)>,
    /// What can be at any place besides.
    anywhere: Names,
    /// An address on it went to memory that is not the stack.
    pub(super) is_kept: bool,
    /// The calls that got an address on it and may have kept it, as [`Root::Put`].
    pub(super) given: Names,
}

impl Stack {
    pub(super) fn places(&self) -> impl Iterator<Item = (i64, u32, Value)> {
        self.places
            .iter()
            .map(|(at, (size, value))| (*at, *size, *value))
    }

    /// Whether anybody else can have an address on it.
    pub(super) fn is_known_to_others(&self) -> bool {
        self.is_kept || self.given != Names::NONE
    }

    pub(super) fn anywhere(&self) -> Names {
        self.anywhere
    }

    /// Below the stack pointer is the place of the next function that is called.
    pub(super) fn forget_below(&mut self, pointer: i64) {
        self.places.retain(|place, _| *place >= pointer);
    }

    fn overlapping(&self, at: i64, size: u32) -> Vec<(i64, u32, Value)> {
        let end = at.saturating_add(size.into());
        self.places()
            .filter(|(place, size, _)| *place < end && at < place.saturating_add((*size).into()))
            .collect()
    }

    pub(super) fn load(&self, book: &mut Book, at: i64, size: u32) -> Value {
        let found = self.overlapping(at, size);
        if let [(place, whole, value)] = found[..]
            && (place, whole) == (at, size)
            && self.anywhere == Names::NONE
        {
            return value;
        }
        let names = found.iter().map(|(_, _, value)| *value).collect::<Vec<_>>();
        let all = names
            .into_iter()
            .fold(self.anywhere, |all, value| all.and(book.of(value)));
        all.value()
    }

    pub(super) fn store(&mut self, book: &mut Book, at: i64, size: u32, value: Value) {
        for (place, old, content) in self.overlapping(at, size) {
            let is_covered =
                at <= place && place.saturating_add(old.into()) <= at.saturating_add(size.into());
            if is_covered {
                self.places.remove(&place);
            } else {
                let rest = book.of(content).value();
                self.places.insert(place, (old, rest));
            }
        }
        // A larger one that starts here is still partly there.
        let (size, value) = match self.places.get(&at) {
            Some((old, rest)) => (*old, book.join(*rest, value)),
            None => (size, value),
        };
        let value = match value {
            Value::Mixed(_) | Value::Unrelated | Value::Left | Value::Number(_) => value,
            Value::Of(..) if size == 8 => value,
            Value::Of(..) => book.of(value).value(),
        };
        self.places.insert(at, (size, value));
    }

    /// Something made from these goes to a place that is not known.
    pub(super) fn store_anywhere(&mut self, book: &mut Book, names: Names) {
        self.anywhere = self.anywhere.and(names);
        for (_, value) in self.places.values_mut() {
            *value = book.of(*value).and(names).value();
        }
    }

    pub(super) fn all(&self, book: &mut Book) -> Names {
        let values = self.places.values();
        values.fold(self.anywhere, |all, (_, value)| all.and(book.of(*value)))
    }

    pub(super) fn join(&mut self, book: &mut Book, other: &Self) {
        for (at, (size, value)) in &other.places {
            let joined = match self.places.get(at) {
                Some((same, mine)) if same == size => (*size, book.join(*mine, *value)),
                Some((old, mine)) => {
                    let names = book.of(*mine).and(book.of(*value));
                    ((*old).max(*size), names.value())
                }
                // On the other path something else can be there, which nobody put there.
                None => (*size, book.of(*value).value()),
            };
            self.places.insert(*at, joined);
        }
        for (at, (_, value)) in &mut self.places {
            if !other.places.contains_key(at) {
                *value = book.of(*value).value();
            }
        }
        self.anywhere = self.anywhere.and(other.anywhere);
        self.is_kept |= other.is_kept;
        self.given = self.given.and(other.given);
    }
}
