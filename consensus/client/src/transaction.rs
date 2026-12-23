use jio_consensus_core::subnets::SubnetworkId;
use jio_consensus_core::tx::Transaction as CoreTransaction;
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};

use crate::input::TransactionInput;
use crate::output::TransactionOutput;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transaction {
    pub version: u16,
    pub inputs: Vec<TransactionInput>,
    pub outputs: Vec<TransactionOutput>,
    pub lock_time: u64,
    pub subnetwork_id: SubnetworkId,
    pub gas: u64,
    pub payload: Vec<u8>,
}

impl Transaction {
    pub fn to_core(&self) -> CoreTransaction {
        CoreTransaction::new(
            self.version,
            self.inputs.iter().cloned().map(Into::into).collect(),
            self.outputs.iter().cloned().map(Into::into).collect(),
            self.lock_time,
            self.subnetwork_id,
            self.gas,
            self.payload.clone(),
        )
    }

    pub fn id(&self) -> Hash {
        jio_consensus_core::hashing::tx::id(&self.to_core())
    }
}

impl From<CoreTransaction> for Transaction {
    fn from(tx: CoreTransaction) -> Self {
        Self {
            version: tx.version,
            inputs: tx.inputs.into_iter().map(Into::into).collect(),
            outputs: tx.outputs.into_iter().map(Into::into).collect(),
            lock_time: tx.lock_time,
            subnetwork_id: tx.subnetwork_id,
            gas: tx.gas,
            payload: tx.payload,
        }
    }
}
