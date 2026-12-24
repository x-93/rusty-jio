//! Fee-prioritized transaction mempool.

use std::collections::{HashMap, HashSet};

use jio_consensus_core::tx::{Transaction, TransactionId, TransactionOutpoint};
use jio_mining_errors::MempoolError;

use crate::feerate::FeeRate;

const DEFAULT_MAX_MEMPOOL_ENTRIES: usize = 50_000;

/// Entry stored in [`Mempool`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MempoolEntry {
    /// Validated transaction.
    pub tx: Transaction,
    /// Computed overall mass.
    pub mass: u64,
    /// Fee paid by the transaction in sompi.
    pub fee: u64,
    /// Derived priority fee rate.
    pub fee_rate: FeeRate,
}

/// Thread-safe-compatible in-memory transaction mempool ordered by [`FeeRate`].
#[derive(Debug, Default)]
pub struct Mempool {
    max_block_mass: u64,
    min_fee_per_gram: u64,
    max_entries: usize,
    entries: HashMap<TransactionId, MempoolEntry>,
    spent_outpoints: HashMap<TransactionOutpoint, TransactionId>,
}

impl Mempool {
    /// Creates a [`Mempool`] enforcing `max_block_mass` and `min_fee_per_gram`.
    pub fn new(max_block_mass: u64, min_fee_per_gram: u64) -> Self {
        Self {
            max_block_mass,
            min_fee_per_gram,
            max_entries: DEFAULT_MAX_MEMPOOL_ENTRIES,
            entries: HashMap::new(),
            spent_outpoints: HashMap::new(),
        }
    }

    /// Returns the number of transactions currently in the mempool.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the mempool is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Inserts `tx` with precomputed `mass` and `fee`, failing closed on duplicates,
    /// coinbase transactions, excessive mass, or insufficient fee rate.
    pub fn insert(&mut self, tx: Transaction, mass: u64, fee: u64) -> Result<(), MempoolError> {
        if tx.is_coinbase() {
            return Err(MempoolError::CoinbaseNotAllowed);
        }
        let id = tx.id();
        if self.entries.contains_key(&id) {
            return Err(MempoolError::DuplicateTransaction(id));
        }
        if mass > self.max_block_mass {
            return Err(MempoolError::ExceedsMaxMass {
                mass,
                max: self.max_block_mass,
            });
        }
        let fee_rate = FeeRate::new(fee, mass);
        if fee_rate.sompi_per_gram() < self.min_fee_per_gram {
            return Err(MempoolError::InsufficientFeeRate);
        }

        let mut tx_outpoints = HashSet::with_capacity(tx.inputs.len());
        for input in &tx.inputs {
            if !tx_outpoints.insert(input.previous_outpoint) {
                return Err(MempoolError::DoubleSpend(input.previous_outpoint));
            }
            if self.spent_outpoints.contains_key(&input.previous_outpoint) {
                return Err(MempoolError::DoubleSpend(input.previous_outpoint));
            }
        }

        if self.max_entries > 0 && self.entries.len() >= self.max_entries {
            if let Some((&evict_id, evict_entry)) = self
                .entries
                .iter()
                .min_by(|a, b| a.1.fee_rate.cmp(&b.1.fee_rate).then_with(|| a.0.cmp(b.0)))
                && fee_rate > evict_entry.fee_rate
            {
                self.remove_transactions(&[evict_id]);
            } else {
                return Err(MempoolError::MempoolFull);
            }
        }

        for op in tx_outpoints {
            self.spent_outpoints.insert(op, id);
        }
        self.entries.insert(
            id,
            MempoolEntry {
                tx,
                mass,
                fee,
                fee_rate,
            },
        );
        Ok(())
    }

    /// Removes transactions matching `tx_ids` (e.g. after block inclusion).
    pub fn remove_transactions(&mut self, tx_ids: &[TransactionId]) {
        for id in tx_ids {
            if let Some(removed) = self.entries.remove(id) {
                for input in &removed.tx.inputs {
                    self.spent_outpoints.remove(&input.previous_outpoint);
                }
            }
        }
    }

    /// Returns `true` if `id` is currently in the mempool.
    pub fn contains(&self, id: &TransactionId) -> bool {
        self.entries.contains_key(id)
    }

    /// Returns the [`MempoolEntry`] for `id`, if present.
    pub fn get(&self, id: &TransactionId) -> Option<&MempoolEntry> {
        self.entries.get(id)
    }

    /// Returns all entries sorted by descending fee rate.
    pub fn prioritized_entries(&self) -> Vec<(TransactionId, &MempoolEntry)> {
        let mut sorted: Vec<(TransactionId, &MempoolEntry)> = self
            .entries
            .iter()
            .map(|(id, entry)| (*id, entry))
            .collect();
        sorted.sort_by(|a, b| b.1.fee_rate.cmp(&a.1.fee_rate).then_with(|| a.0.cmp(&b.0)));
        sorted
    }

    /// Selects highest-fee-rate transactions fitting within `mass_budget`, returning `(txs, total_fees)`.
    pub fn select_transactions(&self, mass_budget: u64) -> (Vec<Transaction>, u64) {
        let mut sorted: Vec<&MempoolEntry> = self.entries.values().collect();
        sorted.sort_by(|a, b| {
            b.fee_rate
                .cmp(&a.fee_rate)
                .then_with(|| a.tx.id().cmp(&b.tx.id()))
        });

        let mut selected = Vec::new();
        let mut used_mass = 0_u64;
        let mut total_fees = 0_u64;
        for entry in sorted {
            if used_mass.saturating_add(entry.mass) <= mass_budget {
                used_mass = used_mass.saturating_add(entry.mass);
                total_fees = total_fees.saturating_add(entry.fee);
                selected.push(entry.tx.clone());
            }
        }
        (selected, total_fees)
    }
}
