//! Context-free transaction validation.

use std::collections::HashSet;

use jio_consensus_core::constants::{MAX_SCRIPT_PUBLIC_KEY_VERSION, MAX_SOMPI, TX_VERSION};
use jio_consensus_core::errors::tx::TxError;
use jio_consensus_core::tx::Transaction;

use crate::processes::transaction_validator::errors::TxValidationError;

/// Validates context-free transaction rules in isolation.
pub fn validate_tx_in_isolation(tx: &Transaction) -> Result<(), TxValidationError> {
    if tx.version > TX_VERSION {
        return Err(TxValidationError::UnsupportedVersion(tx.version));
    }
    if !tx.is_coinbase() && tx.inputs.is_empty() {
        return Err(TxError::NoInputs.into());
    }

    let mut seen_outpoints = HashSet::with_capacity(tx.inputs.len());
    for input in &tx.inputs {
        if !seen_outpoints.insert(input.previous_outpoint) {
            return Err(TxValidationError::DuplicateInput);
        }
    }

    let mut total_out = 0_u64;
    for output in &tx.outputs {
        if output.value == 0 {
            return Err(TxError::ZeroValue.into());
        }
        if output.script_public_key.version > MAX_SCRIPT_PUBLIC_KEY_VERSION {
            return Err(TxValidationError::UnsupportedScriptVersion(
                output.script_public_key.version,
            ));
        }
        total_out = total_out
            .checked_add(output.value)
            .ok_or(TxValidationError::AmountOutOfRange)?;
        if total_out > MAX_SOMPI {
            return Err(TxValidationError::AmountOutOfRange);
        }
    }
    Ok(())
}
