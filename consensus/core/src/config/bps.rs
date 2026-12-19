//! Blocks-per-second target configuration and BPS-scaled protocol parameters.

use crate::KType;

/// Default target blocks per second.
pub const DEFAULT_BPS: u64 = 1;

/// BPS-parameterized consensus constants calculator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BpsConfig {
    /// Target blocks per second (e.g. `1` or `10`).
    pub bps: u64,
}

impl Default for BpsConfig {
    fn default() -> Self {
        Self::new(DEFAULT_BPS)
    }
}

impl BpsConfig {
    /// Creates a [`BpsConfig`] clamped to at least 1 BPS.
    pub const fn new(bps: u64) -> Self {
        Self {
            bps: if bps == 0 { 1 } else { bps },
        }
    }

    /// Target block interval in milliseconds (`1000 / bps`).
    pub const fn target_time_per_block_ms(self) -> u64 {
        let ms = 1_000 / self.bps;
        if ms == 0 { 1 } else { ms }
    }

    /// Recommended GHOSTDAG `K` parameter scaled for block rate.
    pub const fn ghostdag_k(self) -> KType {
        if self.bps <= 1 { 18 } else { 124 }
    }

    /// Recommended difficulty adjustment window size in blocks (~44 minutes at 1 BPS).
    pub const fn difficulty_window_size(self) -> usize {
        (2_641 * self.bps) as usize
    }

    /// Recommended past median time window size in blocks.
    pub const fn past_median_time_window_size(self) -> usize {
        (263 * self.bps) as usize
    }

    /// Recommended finality depth in blue score (~12 hours).
    pub const fn finality_depth(self) -> u64 {
        43_200 * self.bps
    }

    /// Recommended pruning depth in blue score (~24–48 hours).
    pub const fn pruning_depth(self) -> u64 {
        185_798 * self.bps
    }

    /// Recommended coinbase maturity in DAA score (~100 blocks at 1 BPS).
    pub const fn coinbase_maturity(self) -> u64 {
        100 * self.bps
    }
}
