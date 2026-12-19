//! Fee-rate calculation and priority ordering for mempool transaction selection.

use std::cmp::Ordering;

/// Fee rate represented as `fee / mass` without floating-point drift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeeRate {
    /// Fee in sompi.
    pub fee: u64,
    /// Transaction mass in mass units (clamped to `>= 1`).
    pub mass: u64,
}

impl FeeRate {
    /// Creates a [`FeeRate`] from `fee` and `mass`.
    pub const fn new(fee: u64, mass: u64) -> Self {
        Self {
            fee,
            mass: if mass == 0 { 1 } else { mass },
        }
    }

    /// Returns integer sompi per mass unit (`fee / mass`).
    pub const fn sompi_per_gram(self) -> u64 {
        self.fee / self.mass
    }
}

impl Ord for FeeRate {
    fn cmp(&self, other: &Self) -> Ordering {
        let lhs = u128::from(self.fee) * u128::from(other.mass);
        let rhs = u128::from(other.fee) * u128::from(self.mass);
        lhs.cmp(&rhs)
    }
}

impl PartialOrd for FeeRate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
