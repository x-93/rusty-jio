//! Partially Signed Jio Transactions (PSKT) for multi-party & PQ signing workflows.

use std::collections::BTreeMap;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::constants::TX_VERSION;
use jio_consensus_core::subnets::SubnetworkId;
use jio_consensus_core::tx::{
    Transaction, TransactionInput, TransactionOutpoint, TransactionOutput, UtxoEntry,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PsktError {
    #[error("input index {0} out of bounds")]
    InputOutOfBounds(usize),
    #[error("input {0} is missing a finalized signature script")]
    MissingFinalScript(usize),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct PsktInput {
    pub outpoint: TransactionOutpoint,
    pub sequence: u64,
    pub utxo_entry: Option<UtxoEntry>,
    pub partial_sigs: BTreeMap<Vec<u8>, Vec<u8>>,
    pub final_script_sig: Option<Vec<u8>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct PsktOutput {
    pub value: u64,
    pub script_public_key: jio_consensus_core::tx::script_public_key::ScriptPublicKey,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct Pskt {
    pub version: u16,
    pub inputs: Vec<PsktInput>,
    pub outputs: Vec<PsktOutput>,
    pub lock_time: u64,
}

impl Pskt {
    pub fn new(inputs: Vec<PsktInput>, outputs: Vec<PsktOutput>, lock_time: u64) -> Self {
        Self {
            version: TX_VERSION,
            inputs,
            outputs,
            lock_time,
        }
    }

    pub fn add_partial_sig(
        &mut self,
        input_index: usize,
        pubkey: Vec<u8>,
        signature: Vec<u8>,
    ) -> Result<(), PsktError> {
        let input = self
            .inputs
            .get_mut(input_index)
            .ok_or(PsktError::InputOutOfBounds(input_index))?;
        input.partial_sigs.insert(pubkey, signature);
        Ok(())
    }

    pub fn finalize_input(
        &mut self,
        input_index: usize,
        final_script_sig: Vec<u8>,
    ) -> Result<(), PsktError> {
        let input = self
            .inputs
            .get_mut(input_index)
            .ok_or(PsktError::InputOutOfBounds(input_index))?;
        input.final_script_sig = Some(final_script_sig);
        Ok(())
    }

    pub fn extract_transaction(&self) -> Result<Transaction, PsktError> {
        let mut tx_inputs = Vec::with_capacity(self.inputs.len());
        for (idx, input) in self.inputs.iter().enumerate() {
            let sig_script = input
                .final_script_sig
                .clone()
                .ok_or(PsktError::MissingFinalScript(idx))?;
            tx_inputs.push(TransactionInput::new(
                input.outpoint,
                sig_script,
                input.sequence,
                1,
            ));
        }
        let tx_outputs = self
            .outputs
            .iter()
            .map(|o| TransactionOutput::new(o.value, o.script_public_key.clone()))
            .collect();
        Ok(Transaction::new(
            self.version,
            tx_inputs,
            tx_outputs,
            self.lock_time,
            SubnetworkId::NATIVE,
            0,
            Vec::new(),
        ))
    }
}
