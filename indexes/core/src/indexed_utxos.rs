use jio_consensus_core::Hash;
use jio_consensus_core::tx::{TransactionOutpoint, UtxoEntry};

/// Outpoint paired with its unspent [`UtxoEntry`] for address/script queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedUtxoEntry {
    /// Outpoint identifier.
    pub outpoint: TransactionOutpoint,
    /// Unspent entry details.
    pub entry: UtxoEntry,
}

/// Lightweight transaction reference indexed per script public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedTxHistoryEntry {
    pub transaction_id: Hash,
    pub block_daa_score: u64,
}
