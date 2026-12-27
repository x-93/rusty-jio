//! Virtual processor pipeline stage.

pub mod errors;
#[cfg(test)]
pub mod test_block_builder;
#[cfg(test)]
pub mod tests;
pub mod utxo_validation;

use std::sync::{Arc, RwLock};

use jio_consensus_core::block::Block;
use jio_consensus_core::blockstatus::BlockStatus;
use jio_consensus_core::config::params::Params;
use jio_consensus_core::errors::block::BlockError;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::quhash::{QuHash, UtxoQuHashExtensions};
use jio_consensus_core::utxo::utxo_view::UtxoView;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;

use crate::consensus::storage::ConsensusStorage;
use crate::errors::ConsensusError;
use crate::model::stores::ghostdag::GhostdagData;
use crate::model::stores::virtual_state::VirtualState;
use crate::pipeline::virtual_processor::utxo_validation::{
    MergesetResolution, resolve_mergeset_utxos,
};
use crate::processes::coinbase::{calc_block_subsidy, validate_coinbase_transaction};
use crate::processes::ghostdag::protocol::GhostdagManager;

/// Validated UTXO/acceptance resolution prepared before committing any store state.
#[derive(Debug, Clone)]
pub struct PreparedBlock {
    /// Resolved UTXO diff, acceptance data, and total accepted fees.
    pub resolution: MergesetResolution,
}

/// Resolves UTXO transitions, updates `QuHash`, and advances [`VirtualState`].
pub struct VirtualProcessor<'a, S: KeyValueStore> {
    storage: &'a ConsensusStorage<S>,
    params: &'a Params,
    quhash: &'a RwLock<QuHash>,
}

impl<'a, S: KeyValueStore> VirtualProcessor<'a, S> {
    pub const fn new(
        storage: &'a ConsensusStorage<S>,
        params: &'a Params,
        quhash: &'a RwLock<QuHash>,
    ) -> Self {
        Self {
            storage,
            params,
            quhash,
        }
    }

    /// Validates UTXO transitions, `accepted_id_merkle_root`, and coinbase reward bounds
    /// against `base_view` without mutating any consensus store or `QuHash`.
    pub fn prepare_block<V: UtxoView + ?Sized>(
        &self,
        block: &Block,
        _ghostdag_data: &GhostdagData,
        base_view: &V,
        past_median_time: u64,
    ) -> Result<PreparedBlock, ConsensusError> {
        let hash = block.header.hash;
        let resolution = resolve_mergeset_utxos(
            base_view,
            &[(hash, &block.transactions)],
            block.header.daa_score,
            past_median_time,
            self.params.coinbase_maturity,
        )?;

        let expected_accepted_root = resolution.acceptance_data.calc_accepted_id_merkle_root();
        if block.header.accepted_id_merkle_root != expected_accepted_root {
            return Err(
                ConsensusCoreError::from(BlockError::InvalidAcceptedIdMerkleRoot {
                    got: block.header.accepted_id_merkle_root,
                    expected: expected_accepted_root,
                })
                .into(),
            );
        }

        if let Some(coinbase_tx) = block.transactions.first() {
            let max_reward = calc_block_subsidy(self.params, block.header.daa_score)
                .saturating_add(resolution.total_fees);
            validate_coinbase_transaction(coinbase_tx, block.header.blue_score, max_reward)
                .map_err(|e| ConsensusError::Core(ConsensusCoreError::Coinbase(e)))?;
        }

        Ok(PreparedBlock { resolution })
    }

    /// Resolves UTXO diffs for `block`, updates `QuHash` & `VirtualState` (fork-safely),
    /// and marks the block UTXO-valid.
    pub fn process_block(
        &self,
        block: &Block,
        ghostdag_data: &GhostdagData,
    ) -> Result<(), ConsensusError> {
        let hash = block.header.hash;
        let parents = block.header.direct_parents();
        let old_vs = self.storage.virtual_state.get()?;
        let past_median_time = old_vs
            .as_ref()
            .map(|vs| vs.past_median_time)
            .unwrap_or(block.header.timestamp);

        let prepared =
            self.prepare_block(block, ghostdag_data, &*self.storage.utxo_set, past_median_time)?;

        let new_commitment = {
            let mut qh = self.quhash.write().map_err(|_| DbError::LockPoisoned)?;
            qh.apply_utxo_diff(&prepared.resolution.utxo_diff)?;
            qh.finalize()
        };

        self.storage
            .utxo_set
            .apply_diff(&prepared.resolution.utxo_diff)?;
        self.storage
            .utxo_diffs
            .insert(hash, &prepared.resolution.utxo_diff)?;
        self.storage
            .acceptance_data
            .insert(hash, &prepared.resolution.acceptance_data)?;
        self.storage.utxo_commitments.insert(hash, new_commitment)?;

        let current_tips = self.storage.tips.add_tip(hash, parents)?;
        self.storage
            .statuses
            .set(hash, BlockStatus::StatusUTXOValid)?;

        let virtual_gd = GhostdagManager::new(
            self.params.genesis.hash,
            self.params.ghostdag_k,
            Arc::clone(&self.storage.ghostdag),
            Arc::clone(&self.storage.relations),
            Arc::clone(&self.storage.headers),
            Arc::clone(&self.storage.reachability),
        )
        .ghostdag(&current_tips, None)?;

        let virtual_daa = old_vs
            .as_ref()
            .map(|vs| vs.daa_score)
            .unwrap_or(0)
            .max(block.header.daa_score);

        self.storage.virtual_state.set(&VirtualState {
            parents: current_tips,
            daa_score: virtual_daa,
            bits: block.header.bits,
            past_median_time: block.header.timestamp,
            ghostdag_data: virtual_gd,
            utxo_commitment: new_commitment,
        })?;

        Ok(())
    }
}
