//! Network consensus parameters.

use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::Hash;
use jio_math::U256;
use serde::{Deserialize, Serialize};

use crate::KType;
use crate::config::bps::BpsConfig;
use crate::config::constants::ConsensusConstants;
use crate::config::genesis::GenesisBlock;
use crate::errors::config::ConfigError;
use crate::network::{NetworkId, NetworkType};

/// Full consensus configuration for a `rusty-jio` network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct Params {
    /// Human-readable network identifier.
    pub network_id: String,
    /// Target interval between blocks in milliseconds.
    pub target_block_time_ms: u64,
    /// GHOSTDAG anticone bound `K`.
    pub ghostdag_k: KType,
    /// Maximum direct parent references allowed per block.
    pub max_block_parents: u8,
    /// Maximum mergeset size allowed per block.
    pub mergeset_size_limit: u64,
    /// Number of blocks in the DAA sliding window.
    pub difficulty_window_size: usize,
    /// Past median time window size in blocks.
    pub past_median_time_window_size: usize,
    /// Maximum future timestamp deviation tolerance (seconds).
    pub timestamp_deviation_tolerance: u64,
    /// Pruning depth in blue score.
    pub pruning_depth: u64,
    /// Finality depth in blue score.
    pub finality_depth: u64,
    /// Coinbase spend maturity in DAA score.
    pub coinbase_maturity: u64,
    /// Maximum total mass permitted per block.
    pub max_block_mass: u64,
    /// Minimum work target represented as a 256-bit integer.
    pub genesis_difficulty: U256,
    /// Maximum target (easiest PoW difficulty allowed).
    pub max_difficulty_target: U256,
    /// Genesis block hash.
    pub genesis_hash: Hash,
    /// Genesis block definition.
    pub genesis: GenesisBlock,
    /// Pre-deflationary base subsidy in sompi.
    pub pre_deflationary_phase_base_subsidy: u64,
    /// DAA score at which deflationary emission starts.
    pub deflationary_phase_daa_score: u64,
}

/// Compatibility alias retained for existing `consensus` callers.
pub type NetworkParams = Params;

impl Params {
    /// Builds canonical parameters for the specified [`NetworkId`].
    pub fn from_network(network: NetworkId) -> Self {
        let bps = BpsConfig::default();
        let defaults = ConsensusConstants::default();
        let (timestamp, bits, tag): (u64, u32, &[u8]) = match network.network_type {
            NetworkType::Mainnet => (1_700_000_000_000, 0x1e0f_ffff, b"jio-mainnet"),
            NetworkType::Testnet => (1_700_000_001_000, 0x207f_ffff, b"jio-testnet"),
            NetworkType::Devnet => (1_700_000_002_000, 0x207f_ffff, b"jio-devnet"),
            NetworkType::Simnet => (1_700_000_003_000, 0x207f_ffff, b"jio-simnet"),
        };
        let genesis = GenesisBlock::build(timestamp, bits, 0, tag);
        Self {
            network_id: network.to_string(),
            target_block_time_ms: bps.target_time_per_block_ms(),
            ghostdag_k: bps.ghostdag_k(),
            max_block_parents: defaults.max_block_parents,
            mergeset_size_limit: defaults.mergeset_size_limit,
            difficulty_window_size: bps.difficulty_window_size(),
            past_median_time_window_size: bps.past_median_time_window_size(),
            timestamp_deviation_tolerance: defaults.timestamp_deviation_tolerance,
            pruning_depth: bps.pruning_depth(),
            finality_depth: bps.finality_depth(),
            coinbase_maturity: bps.coinbase_maturity(),
            max_block_mass: defaults.max_block_mass,
            genesis_difficulty: U256::ONE,
            max_difficulty_target: U256::MAX,
            genesis_hash: genesis.hash,
            genesis,
            pre_deflationary_phase_base_subsidy: defaults.pre_deflationary_phase_base_subsidy,
            deflationary_phase_daa_score: defaults.deflationary_phase_daa_score,
        }
    }

    /// Returns the derived target blocks per second (`1000 / target_block_time_ms`).
    pub const fn bps(&self) -> u64 {
        let bps = 1_000 / self.target_block_time_ms;
        if bps == 0 { 1 } else { bps }
    }

    /// Validates parameter invariants (non-zero timings, `K > 0`, `pruning_depth > finality_depth`).
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.network_id.trim().is_empty() {
            return Err(ConfigError::EmptyNetworkId);
        }
        if self.target_block_time_ms == 0 {
            return Err(ConfigError::InvalidTargetBlockTime);
        }
        if self.ghostdag_k == 0 {
            return Err(ConfigError::InvalidGhostdagK);
        }
        if self.difficulty_window_size == 0 {
            return Err(ConfigError::InvalidDifficultyWindow);
        }
        if self.pruning_depth <= self.finality_depth {
            return Err(ConfigError::InvalidPruningDepth {
                pruning_depth: self.pruning_depth,
                finality_depth: self.finality_depth,
            });
        }
        Ok(())
    }
}

impl From<NetworkId> for Params {
    fn from(value: NetworkId) -> Self {
        Self::from_network(value)
    }
}

impl Default for Params {
    fn default() -> Self {
        Self::from_network(NetworkId::TESTNET)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_validate_and_genesis_verify() {
        let params = Params::default();
        assert!(params.validate().is_ok());
        assert_eq!(params.genesis_hash, params.genesis.hash);
        assert_eq!(params.genesis.to_header().hash, params.genesis_hash);
        assert!(params.genesis.to_block().verify_merkle_root());

        let mut bad = params;
        bad.pruning_depth = bad.finality_depth;
        assert!(matches!(
            bad.validate(),
            Err(ConfigError::InvalidPruningDepth { .. })
        ));
    }
}
