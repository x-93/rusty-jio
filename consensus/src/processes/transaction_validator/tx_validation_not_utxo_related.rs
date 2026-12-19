//! Non-UTXO contextual transaction validation (lock-time and finality).

use jio_consensus_core::constants::{LOCK_TIME_THRESHOLD, MAX_TX_IN_SEQUENCE_NUM};
use jio_consensus_core::tx::Transaction;

use crate::processes::transaction_validator::errors::TxValidationError;

/// Validates non-UTXO contextual rules (`lock_time` against `block_daa_score` / `past_median_time_ms`).
pub fn validate_tx_not_utxo_related(
    tx: &Transaction,
    block_daa_score: u64,
    past_median_time_ms: u64,
) -> Result<(), TxValidationError> {
    if tx.lock_time == 0 {
        return Ok(());
    }

    let all_final = tx
        .inputs
        .iter()
        .all(|input| input.sequence == MAX_TX_IN_SEQUENCE_NUM);
    if all_final {
        return Ok(());
    }

    let target = if tx.lock_time < LOCK_TIME_THRESHOLD {
        block_daa_score
    } else {
        past_median_time_ms
    };
    if tx.lock_time > target {
        return Err(TxValidationError::LockTimeNotReached);
    }
    Ok(())
}
