//! Closed interval representation `[start, end]` for reachability trees.

use borsh::{BorshDeserialize, BorshSerialize};

/// Reachability tree interval `[start, end]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, BorshSerialize, BorshDeserialize)]
pub struct Interval {
    /// Inclusive lower bound.
    pub start: u64,
    /// Inclusive upper bound.
    pub end: u64,
}

impl Interval {
    /// Creates an interval `[start, end]`.
    pub const fn new(start: u64, end: u64) -> Self {
        Self { start, end }
    }

    /// Returns the number of discrete integer points in `[start, end]`, or `0` if `start > end`.
    pub const fn size(self) -> u64 {
        if self.end < self.start {
            0
        } else {
            self.end - self.start + 1
        }
    }

    /// Returns `true` if `self` contains no integer points.
    pub const fn is_empty(self) -> bool {
        self.end < self.start
    }

    /// Returns `true` if `self` strictly or weakly contains `other` (`self.start <= other.start && other.end <= self.end`).
    pub const fn contains(self, other: Self) -> bool {
        !self.is_empty() && !other.is_empty() && self.start <= other.start && other.end <= self.end
    }

    /// Returns `true` if `self` strictly contains `other` (`self.contains(other) && self != other`).
    pub const fn strictly_contains(self, other: Self) -> bool {
        self.contains(other) && (self.start != other.start || self.end != other.end)
    }

    /// Returns `true` if `self` and `other` share at least one integer point.
    pub const fn overlaps(self, other: Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.start <= other.end
            && other.start <= self.end
    }

    /// Splits the remaining slack of `self` cleanly to allocate a sub-interval of `child_size`.
    pub const fn split_exact(self, child_size: u64) -> Option<(Self, Self)> {
        if child_size == 0 || self.size() < child_size {
            return None;
        }
        let left = Self::new(self.start, self.start + child_size - 1);
        let right = Self::new(self.start + child_size, self.end);
        Some((left, right))
    }
}
