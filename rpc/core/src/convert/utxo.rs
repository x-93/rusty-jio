use crate::model::RpcUtxoEntry;
use jio_consensus_core::tx::UtxoEntry;

impl From<&UtxoEntry> for RpcUtxoEntry {
    fn from(entry: &UtxoEntry) -> Self {
        Self {
            amount: entry.amount,
            script_public_key: entry.script_public_key.script().to_vec(),
            block_daa_score: entry.block_daa_score,
            is_coinbase: entry.is_coinbase,
        }
    }
}
