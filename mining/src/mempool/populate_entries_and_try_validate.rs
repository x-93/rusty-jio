use super::errors::{MempoolError, MempoolResult};
use consensus::processes::transaction_validator::TransactionValidator;
use consensus_core::errors::tx::TxRuleError;
use consensus_core::mass::TxMassCalculator;
use consensus_core::tx::{PopulatedTransaction, Transaction, TransactionId};
use consensus_core::utxo::UtxoView;
use std::collections::HashSet;

pub enum ValidationOutcome {
    Valid { fee: u64, mass: u64 },
    MissingParents(HashSet<TransactionId>),
}

pub fn populate_entries_and_try_validate<V: UtxoView>(
    tx: &Transaction,
    utxo_view: &V,
    validator: &TransactionValidator,
    mass_calculator: &TxMassCalculator,
    max_tx_mass: u64,
    current_daa_score: u64,
) -> MempoolResult<ValidationOutcome> {
    // 1. Isolation validation
    validator
        .validate_tx_in_isolation(tx)
        .map_err(MempoolError::TxRule)?;

    let mass = mass_calculator.calc_tx_mass(tx);
    if mass > max_tx_mass {
        return Err(MempoolError::TxRule(TxRuleError::ExceedsMassLimit(
            mass,
            max_tx_mass,
        )));
    }

    // 2. Check for missing parents in utxo_view
    let mut entries = Vec::with_capacity(tx.inputs.len());
    let mut missing_parents = HashSet::new();
    for input in &tx.inputs {
        match utxo_view.get(&input.previous_outpoint) {
            Some(entry) => entries.push(entry),
            None => {
                missing_parents.insert(input.previous_outpoint.transaction_id);
            }
        }
    }

    if !missing_parents.is_empty() {
        return Ok(ValidationOutcome::MissingParents(missing_parents));
    }

    // 3. Populated validation
    let populated_tx = PopulatedTransaction::new(tx, entries);
    let fee = validator
        .validate_populated_transaction_and_get_fee(&populated_tx, current_daa_score)
        .map_err(MempoolError::TxRule)?;

    Ok(ValidationOutcome::Valid { fee, mass })
}
