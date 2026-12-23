use jio_consensus_core::tx::TransactionOutput as CoreOutput;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionOutput {
    pub value: u64,
    pub script_public_key: ScriptPublicKey,
}

impl From<CoreOutput> for TransactionOutput {
    fn from(o: CoreOutput) -> Self {
        Self {
            value: o.value,
            script_public_key: o.script_public_key,
        }
    }
}

impl From<TransactionOutput> for CoreOutput {
    fn from(o: TransactionOutput) -> Self {
        Self::new(o.value, o.script_public_key)
    }
}
