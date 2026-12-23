use jio_consensus_core::tx::UtxoEntry as CoreUtxoEntry;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UtxoEntry {
    pub amount: u64,
    pub script_public_key: ScriptPublicKey,
    pub block_daa_score: u64,
    pub is_coinbase: bool,
}

impl From<CoreUtxoEntry> for UtxoEntry {
    fn from(u: CoreUtxoEntry) -> Self {
        Self {
            amount: u.amount,
            script_public_key: u.script_public_key,
            block_daa_score: u.block_daa_score,
            is_coinbase: u.is_coinbase,
        }
    }
}

impl From<UtxoEntry> for CoreUtxoEntry {
    fn from(u: UtxoEntry) -> Self {
        Self::new(
            u.amount,
            u.script_public_key,
            u.block_daa_score,
            u.is_coinbase,
        )
    }
}
