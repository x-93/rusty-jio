//! Consensus cache policy builder.

use jio_database::cache::CachePolicy;

/// Builds default consensus cache policies.
pub fn default_cache_policy() -> CachePolicy {
    CachePolicy::default()
}

/// Per-store cache sizing configuration for [`crate::consensus::storage::ConsensusStorage`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CachePolicyBuilder {
    pub headers: CachePolicy,
    pub statuses: CachePolicy,
    pub relations: CachePolicy,
    pub reachability: CachePolicy,
    pub ghostdag: CachePolicy,
    pub block_txs: CachePolicy,
    pub acceptance_data: CachePolicy,
    pub utxo_diffs: CachePolicy,
    pub utxo_commitments: CachePolicy,
}

impl Default for CachePolicyBuilder {
    fn default() -> Self {
        let base = CachePolicy::default();
        Self {
            headers: base,
            statuses: base,
            relations: base,
            reachability: CachePolicy { max_items: 8_192 },
            ghostdag: base,
            block_txs: CachePolicy { max_items: 1_024 },
            acceptance_data: CachePolicy { max_items: 1_024 },
            utxo_diffs: CachePolicy { max_items: 1_024 },
            utxo_commitments: base,
        }
    }
}

impl CachePolicyBuilder {
    /// Creates a low-memory cache policy suitable for embedded or test nodes.
    pub fn low_memory() -> Self {
        let small = CachePolicy { max_items: 256 };
        Self {
            headers: small,
            statuses: small,
            relations: small,
            reachability: small,
            ghostdag: small,
            block_txs: small,
            acceptance_data: small,
            utxo_diffs: small,
            utxo_commitments: small,
        }
    }
}
