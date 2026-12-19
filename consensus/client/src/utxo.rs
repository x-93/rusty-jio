//! Client UTXO entry representation.

use crate::outpoint::TransactionOutpoint;
use crate::output::TransactionOutput;

/// Client-side UTXO entry pairing an outpoint with its output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UtxoEntry {
    /// Referenced outpoint.
    pub outpoint: TransactionOutpoint,
    /// Unspent output details.
    pub output: TransactionOutput,
}
