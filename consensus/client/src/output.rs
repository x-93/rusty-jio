//! Transaction output representation.

use jio_consensus_core::tx::script_public_key::ScriptPublicKey;

/// Client-side transaction output.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TransactionOutput {
    /// Value in base units.
    pub value: u64,
    /// Locking script public key.
    pub script_public_key: ScriptPublicKey,
}
