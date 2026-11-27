use super::errors::{MempoolError, MempoolResult};
use super::model::transactions_pool::TransactionsPool;
use crate::feerate::FeeRate;
use consensus_core::tx::{Transaction, TransactionId};
use std::collections::HashSet;

pub fn check_replace_by_fee(
    tx: &Transaction,
    replacement_fee: u64,
    replacement_mass: u64,
    pool: &TransactionsPool,
) -> MempoolResult<Vec<TransactionId>> {
    let mut conflicting_tx_ids = HashSet::new();

    for input in &tx.inputs {
        if let Some(existing_tx) = pool.get_by_outpoint(&input.previous_outpoint) {
            conflicting_tx_ids.insert(existing_tx.id());
        }
    }

    if conflicting_tx_ids.is_empty() {
        return Ok(Vec::new());
    }

    let mut total_original_fee = 0u64;
    let mut max_original_feerate = FeeRate::default();

    for id in &conflicting_tx_ids {
        if let Some(existing) = pool.get(id) {
            total_original_fee = total_original_fee.saturating_add(existing.fee);
            if existing.feerate > max_original_feerate {
                max_original_feerate = existing.feerate;
            }
        }
    }

    let replacement_feerate = FeeRate::new(replacement_fee, replacement_mass);

    // Rule 1: Replacement fee must be strictly greater than total original fees
    if replacement_fee <= total_original_fee {
        return Err(MempoolError::ReplacementUnderpaying(
            replacement_fee,
            total_original_fee,
        ));
    }

    // Rule 2: Replacement fee-rate must be strictly greater than max original fee-rate
    if replacement_feerate <= max_original_feerate {
        return Err(MempoolError::ReplacementUnderpaying(
            replacement_fee,
            total_original_fee,
        ));
    }

    Ok(conflicting_tx_ids.into_iter().collect())
}
