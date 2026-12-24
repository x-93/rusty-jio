//! Pruning processor pipeline stage.

use jio_consensus_core::config::params::Params;
use jio_database::db::KeyValueStore;
use jio_hashes::Hash;

use crate::consensus::storage::ConsensusStorage;
use crate::errors::ConsensusError;

/// Evaluates pruning-point advancement once chain depth exceeds `pruning_depth`.
pub struct PruningProcessor<'a, S: KeyValueStore> {
    storage: &'a ConsensusStorage<S>,
    params: &'a Params,
}

impl<'a, S: KeyValueStore> PruningProcessor<'a, S> {
    pub const fn new(storage: &'a ConsensusStorage<S>, params: &'a Params) -> Self {
        Self { storage, params }
    }

    /// Returns `Some(pruning_candidate)` if `virtual_daa_score` exceeds `pruning_depth`.
    pub fn check_pruning_ready(
        &self,
        selected_tip: Hash,
        virtual_daa_score: u64,
    ) -> Result<Option<Hash>, ConsensusError> {
        if virtual_daa_score <= self.params.pruning_depth {
            return Ok(None);
        }
        let target_daa = virtual_daa_score.saturating_sub(self.params.pruning_depth);
        let mut cursor = Some(selected_tip);
        while let Some(hash) = cursor {
            let Some(hdr) = self.storage.headers.get_header(hash)? else {
                break;
            };
            if hdr.daa_score <= target_daa {
                return Ok(Some(hash));
            }
            cursor = self
                .storage
                .ghostdag
                .get(hash)?
                .map(|gd| gd.selected_parent)
                .filter(|&sp| sp != Hash::ZERO)
                .or_else(|| hdr.direct_parents().first().copied());
        }
        Ok(None)
    }
}
