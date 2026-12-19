//! Transaction input representation.

use crate::outpoint::TransactionOutpoint;

/// Client-side transaction input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransactionInput {
    /// Referenced previous output.
    pub previous_outpoint: TransactionOutpoint,
    /// Unlocking signature script bytes.
    pub signature_script: Vec<u8>,
}
