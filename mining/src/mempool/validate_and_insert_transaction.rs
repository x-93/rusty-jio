use super::check_transaction_standard::check_transaction_standard;
use super::context::MempoolValidationContext;
use super::errors::{MempoolError, MempoolResult};
use super::model::orphan_pool::OrphanPool;
use super::model::transactions_pool::TransactionsPool;
use super::model::tx::MempoolTransaction;
use super::model::utxo_set::MempoolUtxoView;
use super::populate_entries_and_try_validate::{
    ValidationOutcome, populate_entries_and_try_validate,
};
use super::remove_transaction::remove_transaction_and_descendants;
use super::replace_by_fee::check_replace_by_fee;
use consensus_core::tx::{Transaction, TransactionId};
use consensus_core::utxo::UtxoView;
use std::sync::Arc;

#[derive(Debug, PartialEq, Eq)]
pub enum InsertionResult {
    Accepted(TransactionId),
    Orphan(TransactionId),
}

pub fn validate_and_insert_transaction<V: UtxoView>(
    tx: Arc<Transaction>,
    pool: &mut TransactionsPool,
    orphan_pool: &mut OrphanPool,
    ctx: &MempoolValidationContext<V>,
) -> MempoolResult<InsertionResult> {
    let tx_id = tx.id();

    // 1. Standardness check
    check_transaction_standard(&tx, ctx.config)?;

    // 2. Already in mempool or orphan pool
    if pool.contains(&tx_id) {
        return Err(MempoolError::AlreadyInMempool(tx_id));
    }
    if orphan_pool.contains(&tx_id) {
        return Err(MempoolError::AlreadyInOrphanPool(tx_id));
    }

    // 3. Capacity checks
    if pool.len() >= ctx.config.maximum_transaction_count {
        return Err(MempoolError::MempoolIsFull(
            pool.len(),
            ctx.config.maximum_transaction_count,
        ));
    }

    // 4. Validate transaction against overlay UTXO view
    let overlay_view = MempoolUtxoView::new(ctx.consensus_utxo_view, pool, ctx.current_daa_score);
    let validation_outcome = populate_entries_and_try_validate(
        &tx,
        &overlay_view,
        ctx.transaction_validator,
        ctx.mass_calculator,
        ctx.config.maximum_transaction_mass,
        ctx.current_daa_score,
    )?;

    match validation_outcome {
        ValidationOutcome::MissingParents(parents) => {
            orphan_pool.insert(tx, parents);
            Ok(InsertionResult::Orphan(tx_id))
        }
        ValidationOutcome::Valid { fee, mass } => {
            // Check minimum relay fee
            if fee < ctx.config.minimum_relay_transaction_fee {
                return Err(MempoolError::Underpaying(
                    fee,
                    ctx.config.minimum_relay_transaction_fee,
                ));
            }

            // Check RBF / conflicting inputs
            let conflicting_ids = check_replace_by_fee(&tx, fee, mass, pool)?;
            for conflict_id in conflicting_ids {
                remove_transaction_and_descendants(&conflict_id, pool);
            }

            // Check mass limit
            if pool.total_mass() + mass > ctx.config.maximum_transaction_mass {
                return Err(MempoolError::MempoolIsFull(
                    pool.len(),
                    ctx.config.maximum_transaction_count,
                ));
            }

            // Insert into active pool
            let mempool_tx = MempoolTransaction::new(
                tx,
                fee,
                mass,
                ctx.current_daa_score,
                ctx.current_timestamp,
            );
            pool.insert(mempool_tx);

            Ok(InsertionResult::Accepted(tx_id))
        }
    }
}
