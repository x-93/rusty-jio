//! Consensus configuration constants and emission defaults.

use crate::constants::SOMPI_PER_JIO;

/// Default target block time in milliseconds (1 BPS).
pub const DEFAULT_TARGET_BLOCK_TIME_MS: u64 = 1_000;

/// Default maximum block mass in mass units.
pub const DEFAULT_MAX_BLOCK_MASS: u64 = 500_000;

/// Default maximum direct parents referenced by a single block.
pub const DEFAULT_MAX_BLOCK_PARENTS: u8 = 10;

/// Default maximum number of blocks allowed in a mergeset.
pub const DEFAULT_MERGESET_SIZE_LIMIT: u64 = 180;

/// Default timestamp deviation tolerance in seconds.
pub const DEFAULT_TIMESTAMP_DEVIATION_TOLERANCE: u64 = 132;

/// Initial block reward subsidy before deflationary halving schedule (in sompi).
pub const DEFAULT_PRE_DEFLATIONARY_SUBSIDY: u64 = 500 * SOMPI_PER_JIO;

/// DAA score at which deflationary emission begins.
pub const DEFAULT_DEFLATIONARY_PHASE_DAA_SCORE: u64 = 15_768_000;

/// Shared consensus constants bundle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConsensusConstants {
    /// Target block interval in milliseconds.
    pub target_time_per_block_ms: u64,
    /// Maximum total mass allowed per block.
    pub max_block_mass: u64,
    /// Maximum direct parent count per block.
    pub max_block_parents: u8,
    /// Maximum mergeset size limit.
    pub mergeset_size_limit: u64,
    /// Maximum future timestamp deviation tolerance (seconds).
    pub timestamp_deviation_tolerance: u64,
    /// Coinbase reward before deflationary phase (sompi).
    pub pre_deflationary_phase_base_subsidy: u64,
    /// DAA score transitioning to deflationary phase.
    pub deflationary_phase_daa_score: u64,
}

impl Default for ConsensusConstants {
    fn default() -> Self {
        Self {
            target_time_per_block_ms: DEFAULT_TARGET_BLOCK_TIME_MS,
            max_block_mass: DEFAULT_MAX_BLOCK_MASS,
            max_block_parents: DEFAULT_MAX_BLOCK_PARENTS,
            mergeset_size_limit: DEFAULT_MERGESET_SIZE_LIMIT,
            timestamp_deviation_tolerance: DEFAULT_TIMESTAMP_DEVIATION_TOLERANCE,
            pre_deflationary_phase_base_subsidy: DEFAULT_PRE_DEFLATIONARY_SUBSIDY,
            deflationary_phase_daa_score: DEFAULT_DEFLATIONARY_PHASE_DAA_SCORE,
        }
    }
}
