pub mod check_transaction_standard;
pub mod config;
pub mod context;
pub mod errors;
pub mod handle_new_block_transactions;
pub mod model;
pub mod populate_entries_and_try_validate;
pub mod remove_transaction;
pub mod replace_by_fee;
pub mod validate_and_insert_transaction;

pub use config::MempoolConfig;
pub use context::MempoolValidationContext;
pub use errors::{MempoolError, MempoolResult};
pub use model::{MempoolTransaction, MempoolUtxoView, OrphanPool, TransactionsPool};
pub use validate_and_insert_transaction::InsertionResult;

use consensus::processes::transaction_validator::TransactionValidator;
use consensus_core::block::Block;
use consensus_core::mass::TxMassCalculator;
use consensus_core::tx::{Transaction, TransactionId};
use consensus_core::utxo::UtxoView;
use parking_lot::RwLock;
use std::sync::Arc;

pub struct Mempool {
    config: MempoolConfig,
    pool: RwLock<TransactionsPool>,
    orphan_pool: RwLock<OrphanPool>,
    mass_calculator: TxMassCalculator,
    coinbase_maturity: u64,
    transaction_validator: TransactionValidator,
}

impl Mempool {
    pub fn new(
        config: MempoolConfig,
        mass_calculator: TxMassCalculator,
        coinbase_maturity: u64,
    ) -> Self {
        let orphan_limit = config.orphan_pool_size_limit;
        let transaction_validator = TransactionValidator::new(
            10_000,
            10_000,
            10_000,
            10_000,
            18,
            150,
            coinbase_maturity,
        );
        Self {
            config,
            pool: RwLock::new(TransactionsPool::new()),
            orphan_pool: RwLock::new(OrphanPool::new(orphan_limit)),
            mass_calculator,
            coinbase_maturity,
            transaction_validator,
        }
    }

    pub fn config(&self) -> &MempoolConfig {
        &self.config
    }

    pub fn len(&self) -> usize {
        self.pool.read().len()
    }

    pub fn is_empty(&self) -> bool {
        self.pool.read().is_empty()
    }

    pub fn total_mass(&self) -> u64 {
        self.pool.read().total_mass()
    }

    pub fn contains_transaction(&self, id: &TransactionId) -> bool {
        self.pool.read().contains(id)
    }

    pub fn get_transaction(&self, id: &TransactionId) -> Option<MempoolTransaction> {
        self.pool.read().get(id).cloned()
    }

    pub fn get_all_transactions(&self) -> Vec<MempoolTransaction> {
        self.pool.read().all_transactions().cloned().collect()
    }

    pub fn validate_and_insert_transaction<V: UtxoView>(
        &self,
        tx: Arc<Transaction>,
        consensus_utxo_view: &V,
        current_daa_score: u64,
        current_timestamp: u64,
    ) -> MempoolResult<InsertionResult> {
        let mut pool = self.pool.write();
        let mut orphan_pool = self.orphan_pool.write();
        let ctx = MempoolValidationContext::new(
            consensus_utxo_view,
            &self.mass_calculator,
            &self.transaction_validator,
            &self.config,
            current_daa_score,
            current_timestamp,
            self.coinbase_maturity,
        );

        validate_and_insert_transaction::validate_and_insert_transaction(
            tx,
            &mut pool,
            &mut orphan_pool,
            &ctx,
        )
    }

    pub fn handle_new_block_transactions<V: UtxoView>(
        &self,
        block: &Block,
        consensus_utxo_view: &V,
        current_daa_score: u64,
        current_timestamp: u64,
    ) -> Vec<TransactionId> {
        let mut pool = self.pool.write();
        let mut orphan_pool = self.orphan_pool.write();
        let ctx = MempoolValidationContext::new(
            consensus_utxo_view,
            &self.mass_calculator,
            &self.transaction_validator,
            &self.config,
            current_daa_score,
            current_timestamp,
            self.coinbase_maturity,
        );

        handle_new_block_transactions::handle_new_block_transactions(
            block,
            &mut pool,
            &mut orphan_pool,
            &ctx,
        )
    }

    /// Selects candidates ordered by fee-rate descending for block template generation.
    pub fn select_transactions_for_block(
        &self,
        max_mass: u64,
    ) -> (Vec<Arc<Transaction>>, u64, u64) {
        let pool = self.pool.read();
        let mut selected = Vec::new();
        let mut accumulated_mass = 0u64;
        let mut total_fees = 0u64;

        for mempool_tx in pool.iter_by_feerate_desc() {
            if accumulated_mass + mempool_tx.mass > max_mass {
                continue;
            }
            accumulated_mass += mempool_tx.mass;
            total_fees += mempool_tx.fee;
            selected.push(mempool_tx.transaction.clone());
        }

        (selected, accumulated_mass, total_fees)
    }
}
