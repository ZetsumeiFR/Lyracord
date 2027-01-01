//! The highest value that a register can have on every path. It proves how many entries of a table can be
//! read.

use crate::code::{Comparison, Condition, Extension};

/// What is proven about the size of the number in a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limit {
    /// The whole register is at most this.
    whole: u64,
    /// So many of its low bits are at most this. A comparison of half a register says no more.
    part: Option<(u8, u64)>,
}

impl Limit {
    pub(crate) const NONE: Self = Self::at_most(u64::MAX);

    pub(crate) const fn at_most(highest: u64) -> Self {
        Self {
            whole: highest,
            part: None,
        }
    }

    /// The highest whole value, when something has checked it. That a number fits into a byte or into half a
    /// register is no check, and says nothing about the table that it selects from.
    pub(crate) fn checked(self) -> Option<u64> {
        let is_width = [8, 16, 32, 64].map(all_of).contains(&self.whole);
        (!is_width).then_some(self.whole)
    }

    /// The highest value of the low bits.
    fn low(self, bits: u8) -> u64 {
        let all = all_of(bits);
        let part = match self.part {
            Some((known, highest)) if known >= bits => highest.min(all),
            _ => all,
        };
        part.min(self.whole)
    }

    pub(crate) fn extended(self, extension: Extension) -> Self {
        match extension {
            Extension::None => self,
            Extension::Zero { bytes } => Self::at_most(self.low(8 * bytes)),
            Extension::Sign32 => {
                let low = self.low(32);
                if low <= all_of(31) {
                    Self::at_most(low)
                } else {
                    Self::NONE
                }
            }
        }
    }

    /// What holds when either of two paths was taken.
    pub(crate) fn or(self, other: Self) -> Self {
        let part = match (self.part, other.part) {
            (Some((bits, first)), Some((same, second))) if bits == same => {
                Some((bits, first.max(second)))
            }
            _ => None,
        };
        Self {
            whole: self.whole.max(other.whole),
            part,
        }
    }

    /// What is left on one side of a branch behind a comparison of this register.
    pub(crate) fn behind(
        self,
        comparison: Comparison,
        condition: Condition,
        is_taken: bool,
    ) -> Self {
        let highest = match (condition, is_taken) {
            (Condition::Below, true) | (Condition::NotBelow, false) => {
                comparison.with.checked_sub(1)
            }
            (Condition::NotAbove, true) | (Condition::Above, false) => Some(comparison.with),
            (Condition::Below | Condition::NotAbove, false)
            | (Condition::NotBelow | Condition::Above, true)
            | (Condition::Other, _) => None,
        };
        let Some(highest) = highest else {
            return self;
        };
        let bits = comparison.bits;
        Self {
            // Nothing is in the other bits when the whole is no larger than the part.
            whole: if self.whole <= all_of(bits) {
                self.whole.min(highest)
            } else {
                self.whole
            },
            part: Some((bits, highest.min(self.low(bits)))),
        }
    }
}

fn all_of(bits: u8) -> u64 {
    u64::MAX >> (64 - bits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::code::registers;

    const CONDITIONS: [Condition; 5] = [
        Condition::Below,
        Condition::NotBelow,
        Condition::Above,
        Condition::NotAbove,
        Condition::Other,
    ];

    /// Numbers at every edge of 8, 16, 32 and 64 bits.
    fn numbers() -> Vec<u64> {
        let edges = [0, 3, 7, 8, 15, 16, 31, 32, 63].map(|bit| 1_u64 << bit);
        let near = |edge: u64| [edge.wrapping_sub(1), edge, edge + 1, !edge];
        edges
            .into_iter()
            .flat_map(near)
            .chain([0, 5, 0x1_0000_0005])
            .collect()
    }

    fn goes(condition: Condition, value: u64, with: u64) -> bool {
        match condition {
            Condition::Below => value < with,
            Condition::NotBelow => value >= with,
            Condition::Above => value > with,
            Condition::NotAbove => value <= with,
            Condition::Other => value.is_multiple_of(2),
        }
    }

    fn extend(value: u64, extension: Extension) -> u64 {
        match extension {
            Extension::None => value,
            Extension::Sign32 => i64::from((value as u32).cast_signed()).cast_unsigned(),
            Extension::Zero { bytes } => value & all_of(8 * bytes),
        }
    }

    fn holds(limit: Limit, value: u64) -> bool {
        let of_part = |(bits, highest)| value & all_of(bits) <= highest;
        value <= limit.whole && limit.part.is_none_or(of_part)
    }

    /// Runs comparisons and copies with real numbers: what is proven has to hold for each of them.
    #[test]
    fn no_number_is_above_its_limit() {
        let [register, ..] = registers();
        let extensions = [
            Extension::None,
            Extension::Sign32,
            Extension::Zero { bytes: 1 },
            Extension::Zero { bytes: 2 },
            Extension::Zero { bytes: 4 },
        ];
        let numbers = numbers();
        for &value in &numbers {
            for start in [Limit::NONE, Limit::at_most(value)] {
                for first in extensions {
                    let (value, limit) = (extend(value, first), start.extended(first));
                    assert!(holds(limit, value), "{value:#x} {first:?} {limit:?}");
                    for bits in [8, 16, 32, 64] {
                        for with in numbers.iter().map(|with| with & all_of(bits)) {
                            for condition in CONDITIONS {
                                let comparison = Comparison {
                                    register,
                                    bits,
                                    with,
                                };
                                let is_taken = goes(condition, value & all_of(bits), with);
                                let limit = limit.behind(comparison, condition, is_taken);
                                for second in extensions {
                                    let limit = limit.extended(second);
                                    assert!(
                                        holds(limit, extend(value, second)),
                                        "{value:#x} {comparison:?} {condition:?} {second:?} {limit:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_bounds_check_gives_the_last_index() {
        let [register, ..] = registers();
        let check = |bits| Comparison {
            register,
            bits,
            with: 6,
        };
        let half = Limit::at_most(u64::from(u32::MAX));
        for (condition, is_taken, highest) in [
            (Condition::Above, false, Some(6)),
            (Condition::NotAbove, true, Some(6)),
            (Condition::NotBelow, false, Some(5)),
            (Condition::Below, true, Some(5)),
            (Condition::Above, true, None),
            (Condition::Other, true, None),
        ] {
            let limit = half.behind(check(32), condition, is_taken);
            assert_eq!(limit.checked(), highest, "{condition:?} {is_taken}");
        }
        let unknown = Limit::NONE.behind(check(32), Condition::Above, false);
        assert_eq!(unknown.checked(), None, "the upper half is not known");
        let low = unknown.extended(Extension::Zero { bytes: 4 });
        assert_eq!(low.checked(), Some(6));
        assert_eq!(low.or(Limit::at_most(9)).checked(), Some(9));
        assert_eq!(low.or(Limit::NONE).checked(), None);
    }
}
