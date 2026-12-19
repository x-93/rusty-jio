//! Transaction outpoint identifier.

use jio_hashes::Hash;

/// Identifies a specific output of a prior transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct TransactionOutpoint {
    /// Transaction hash.
    pub transaction_id: Hash,
    /// Output index within that transaction.
    pub index: u32,
}
