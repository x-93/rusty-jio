use jio_consensus_core::tx::TransactionInput as CoreInput;
use serde::{Deserialize, Serialize};

use crate::outpoint::TransactionOutpoint;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransactionInput {
    pub previous_outpoint: TransactionOutpoint,
    pub signature_script: Vec<u8>,
    pub sequence: u64,
    pub sig_op_count: u8,
}

impl From<CoreInput> for TransactionInput {
    fn from(i: CoreInput) -> Self {
        Self {
            previous_outpoint: i.previous_outpoint.into(),
            signature_script: i.signature_script,
            sequence: i.sequence,
            sig_op_count: i.sig_op_count,
        }
    }
}

impl From<TransactionInput> for CoreInput {
    fn from(i: TransactionInput) -> Self {
        Self::new(
            i.previous_outpoint.into(),
            i.signature_script,
            i.sequence,
            i.sig_op_count,
        )
    }
}
