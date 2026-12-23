use jio_consensus_core::tx::TransactionOutpoint as CoreOutpoint;
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionOutpoint {
    pub transaction_id: Hash,
    pub index: u32,
}

impl From<CoreOutpoint> for TransactionOutpoint {
    fn from(o: CoreOutpoint) -> Self {
        Self {
            transaction_id: o.transaction_id,
            index: o.index,
        }
    }
}

impl From<TransactionOutpoint> for CoreOutpoint {
    fn from(o: TransactionOutpoint) -> Self {
        Self::new(o.transaction_id, o.index)
    }
}
