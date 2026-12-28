//! Header processor pipeline stage.

use std::collections::HashSet;
use std::sync::Arc;

use jio_consensus_core::blockstatus::BlockStatus;
use jio_consensus_core::config::params::Params;
use jio_consensus_core::errors::block::BlockError;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::header::Header;
use jio_database::db::KeyValueStore;
use jio_pow::EpochScratchpad;

use crate::consensus::storage::ConsensusStorage;
use crate::errors::ConsensusError;
use crate::model::stores::ghostdag::GhostdagData;
use crate::pipeline::header_processor::post_pow_validation::validate_header_pow;
use crate::pipeline::header_processor::pre_ghostdag_validation::validate_header_pre_ghostdag;
use crate::pipeline::header_processor::pre_pow_validation::validate_header_pre_pow_with_statuses;
use crate::processes::difficulty::calc_next_difficulty_bits;
use crate::processes::ghostdag::protocol::GhostdagManager;
use crate::processes::past_median_time::calc_past_median_time;
use crate::processes::reachability::tree::ReachabilityTree;
use crate::processes::window::collect_dag_daa_and_pmt_windows;

/// Validates structural integrity of `header.parents_by_level`.
///
/// Ensures level count stays within `max_block_level + 1`, no level is empty,
/// and superblock levels (`>= 1`) contain no duplicate parent hashes.
pub fn validate_parents_by_level(header: &Header, params: &Params) -> Result<(), ConsensusError> {
    let max_levels = usize::from(params.max_block_level).saturating_add(1);
    if header.parents_by_level.len() > max_levels {
        return Err(ConsensusCoreError::from(BlockError::InvalidParentsByLevel).into());
    }
    for (level_idx, level) in header.parents_by_level.iter().enumerate() {
        if level.is_empty() {
            return Err(ConsensusCoreError::from(BlockError::InvalidParentsByLevel).into());
        }
        if level_idx > 0 {
            let mut seen = HashSet::with_capacity(level.len());
            for &h in level {
                if !seen.insert(h) {
                    return Err(ConsensusCoreError::from(BlockError::InvalidParentsByLevel).into());
                }
            }
        }
    }
    Ok(())
}

/// Processes and persists block headers through Pre-PoW, PoW, GHOSTDAG, PMT/DAA, and Reachability.
pub struct HeaderProcessor<'a, S: KeyValueStore> {
    storage: &'a ConsensusStorage<S>,
    params: &'a Params,
}

impl<'a, S: KeyValueStore> HeaderProcessor<'a, S> {
    pub const fn new(storage: &'a ConsensusStorage<S>, params: &'a Params) -> Self {
        Self { storage, params }
    }

    /// Computes the deterministic past median time derived strictly from `selected_parent`.
    pub fn calc_parent_past_median_time(
        &self,
        selected_parent: jio_hashes::Hash,
        sp_daa_score: u64,
    ) -> Result<u64, ConsensusError> {
        let pmt_len = self
            .params
            .past_median_time_window_size(sp_daa_score)
            .max(1);
        let samples = collect_dag_daa_and_pmt_windows(
            &self.storage.headers,
            &self.storage.ghostdag,
            selected_parent,
            0,
            pmt_len,
        )?;
        Ok(calc_past_median_time(
            &samples.pmt_timestamps,
            self.params.genesis.timestamp,
        ))
    }

    /// Strictly validates `header.bits` and `header.daa_score` against the block's
    /// parent-derived DAA window.
    ///
    /// Note: `pruning_point` and `accepted_id_merkle_root` header checks depend on
    /// pruning/UTXO-commitment stores deferred to `CONS-008`.
    pub fn validate_header_daa_and_bits(
        &self,
        header: &Header,
        ghostdag_data: &GhostdagData,
    ) -> Result<(), ConsensusError> {
        let sp = ghostdag_data.selected_parent;
        let sp_compact = self.storage.headers.get_compact(sp)?;
        let sp_daa_score = sp_compact.map_or(0, |c| c.daa_score);
        let sp_bits = sp_compact.map_or(self.params.genesis.bits, |c| c.bits);

        let expected_daa_score = sp_daa_score.saturating_add(ghostdag_data.mergeset_size() as u64);
        if header.daa_score != expected_daa_score {
            return Err(ConsensusCoreError::from(BlockError::InvalidDaaScore {
                got: header.daa_score,
                expected: expected_daa_score,
            })
            .into());
        }

        let daa_len = self.params.difficulty_window_size(sp_daa_score).max(1);
        let samples = collect_dag_daa_and_pmt_windows(
            &self.storage.headers,
            &self.storage.ghostdag,
            sp,
            daa_len,
            0,
        )?;
        let daa_count = samples
            .daa_timestamps
            .len()
            .min(samples.daa_targets.len())
            .min(daa_len);
        let expected_bits = if daa_count >= 2 {
            calc_next_difficulty_bits(
                &samples.daa_timestamps[..daa_count],
                &samples.daa_targets[..daa_count],
                self.params.target_time_per_block,
                self.params.max_difficulty_target,
            )
            .unwrap_or(sp_bits)
        } else {
            sp_bits
        };
        if header.bits != expected_bits {
            return Err(ConsensusCoreError::from(BlockError::InvalidDifficultyBits {
                got: header.bits,
                expected: expected_bits,
            })
            .into());
        }
        Ok(())
    }

    /// Validates `header` and computes [`GhostdagData`] without mutating storage.
    pub fn validate_header_stage(
        &self,
        header: &Header,
        scratchpad: Arc<EpochScratchpad>,
    ) -> Result<GhostdagData, ConsensusError> {
        validate_header_pre_ghostdag(header, self.params)?;
        validate_parents_by_level(header, self.params)?;
        validate_header_pre_pow_with_statuses(
            header,
            &self.storage.headers,
            &self.storage.statuses,
        )?;
        validate_header_pow(header, scratchpad)?;

        let parents = header.direct_parents();
        let ghostdag_data = GhostdagManager::new(
            self.params.genesis.hash,
            self.params.ghostdag_k,
            Arc::clone(&self.storage.ghostdag),
            Arc::clone(&self.storage.relations),
            Arc::clone(&self.storage.headers),
            Arc::clone(&self.storage.reachability),
        )
        .ghostdag(parents)?;

        let mergeset_size = ghostdag_data.mergeset_size() as u64;
        if mergeset_size > self.params.mergeset_size_limit {
            return Err(
                ConsensusCoreError::from(BlockError::MergesetSizeLimitExceeded {
                    actual: mergeset_size,
                    max: self.params.mergeset_size_limit,
                })
                .into(),
            );
        }

        let sp_daa_score = self
            .storage
            .headers
            .get_compact(ghostdag_data.selected_parent)?
            .map_or(0, |c| c.daa_score);

        // Deterministic parent-derived PMT check (independent of global virtual state).
        let parent_pmt =
            self.calc_parent_past_median_time(ghostdag_data.selected_parent, sp_daa_score)?;
        if header.timestamp <= parent_pmt {
            return Err(ConsensusCoreError::TimeTooOld {
                timestamp: header.timestamp,
                past_median_time: parent_pmt,
            }
            .into());
        }

        if header.blue_score != ghostdag_data.blue_score {
            return Err(ConsensusCoreError::from(BlockError::InvalidBlueScore {
                got: header.blue_score,
                expected: ghostdag_data.blue_score,
            })
            .into());
        }
        if header.blue_work != ghostdag_data.blue_work {
            return Err(ConsensusCoreError::from(BlockError::InvalidBlueWork {
                got: header.blue_work,
                expected: ghostdag_data.blue_work,
            })
            .into());
        }

        // Enforce DAA score & difficulty target strictly at ALL depths (no early-depth bypass).
        self.validate_header_daa_and_bits(header, &ghostdag_data)?;

        Ok(ghostdag_data)
    }

    /// Persists a validated `header` and its [`GhostdagData`] to consensus stores.
    pub fn commit_header(
        &self,
        header: &Header,
        ghostdag_data: &GhostdagData,
    ) -> Result<(), ConsensusError> {
        let parents = header.direct_parents();
        self.storage.headers.insert(header)?;
        self.storage.relations.insert(header.hash, parents)?;
        let mergeset: Vec<jio_hashes::Hash> = ghostdag_data
            .mergeset_blues
            .iter()
            .chain(ghostdag_data.mergeset_reds.iter())
            .copied()
            .filter(|&h| h != header.hash && h != ghostdag_data.selected_parent)
            .collect();
        ReachabilityTree::new(&self.storage.reachability).add_dag_block_with_mergeset(
            header.hash,
            ghostdag_data.selected_parent,
            &mergeset,
        )?;
        self.storage.ghostdag.insert(header.hash, ghostdag_data)?;
        self.storage
            .statuses
            .set(header.hash, BlockStatus::StatusHeaderOnly)?;
        Ok(())
    }

    /// Validates `header`, computes [`GhostdagData`], and persists header + DAG metadata.
    pub fn process_header(
        &self,
        header: &Header,
        scratchpad: Arc<EpochScratchpad>,
    ) -> Result<GhostdagData, ConsensusError> {
        let ghostdag_data = self.validate_header_stage(header, scratchpad)?;
        self.commit_header(header, &ghostdag_data)?;
        Ok(ghostdag_data)
    }
}

#[cfg(test)]
mod tests {
    use jio_consensus_core::config::params::MAINNET_PARAMS;
    use jio_consensus_core::constants::BLOCK_VERSION;
    use jio_database::MemoryStore;
    use jio_hashes::Hash;
    use jio_pow::State as PowState;

    use super::*;
    use crate::consensus::ConsensusEngine;
    use crate::processes::difficulty::calc_work;

    const TEST_BITS: u32 = 0x207f_ffff;

    fn mine_hdr(pad: Arc<EpochScratchpad>, mut h: Header) -> Header {
        let state = PowState::with_epoch(&h, pad).expect("pow");
        h.nonce = (0_u64..100_000)
            .find(|&n| state.check_pow(n).0)
            .expect("easy nonce");
        h.finalize();
        h
    }

    #[test]
    fn parent_derived_pmt_rejects_old_timestamp_independently_of_global_virtual_pmt() {
        let mut params = MAINNET_PARAMS;
        params.genesis.bits = TEST_BITS;
        params.genesis.hash = Header::from(&params.genesis).hash;
        let engine = ConsensusEngine::new(params.clone(), MemoryStore::new()).expect("engine");
        let pad = engine.epoch_scratchpad(engine.epoch_seed()).expect("pad");
        let genesis = params.genesis.hash;
        let hp = HeaderProcessor::new(engine.storage(), engine.params());

        // Advance global virtual state PMT far into the future via a separate child branch.
        let future_child = mine_hdr(
            Arc::clone(&pad),
            Header::new_finalized(
                BLOCK_VERSION,
                vec![vec![genesis]],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                params.genesis.timestamp + 10_000_000,
                TEST_BITS,
                0,
                params.genesis.daa_score + 1,
                calc_work(params.genesis.bits),
                1,
                Hash::ZERO,
            ),
        );
        let future_gd = hp
            .process_header(&future_child, Arc::clone(&pad))
            .expect("future child header");
        engine
            .storage()
            .virtual_state
            .set(&crate::model::stores::virtual_state::VirtualState {
                parents: vec![future_child.hash],
                daa_score: future_child.daa_score,
                bits: future_child.bits,
                past_median_time: future_child.timestamp,
                ghostdag_data: future_gd,
                utxo_commitment: Hash::ZERO,
            })
            .expect("advance global virtual PMT");

        // A sibling of genesis with timestamp > genesis.timestamp MUST be accepted
        // even though global virtual PMT is far ahead.
        let valid_sibling = mine_hdr(
            Arc::clone(&pad),
            Header::new_finalized(
                BLOCK_VERSION,
                vec![vec![genesis]],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                params.genesis.timestamp + 1_000,
                TEST_BITS,
                0,
                params.genesis.daa_score + 1,
                calc_work(params.genesis.bits),
                1,
                Hash::ZERO,
            ),
        );
        assert!(
            hp.validate_header_stage(&valid_sibling, Arc::clone(&pad))
                .is_ok()
        );

        // A sibling with timestamp <= genesis.timestamp MUST fail with TimeTooOld (not ZeroTimestamp).
        let stale_sibling = mine_hdr(
            pad,
            Header::new_finalized(
                BLOCK_VERSION,
                vec![vec![genesis]],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                params.genesis.timestamp,
                TEST_BITS,
                0,
                params.genesis.daa_score + 1,
                calc_work(params.genesis.bits),
                1,
                Hash::ZERO,
            ),
        );
        assert_eq!(
            hp.validate_header_stage(
                &stale_sibling,
                engine.epoch_scratchpad(engine.epoch_seed()).expect("pad")
            ),
            Err(ConsensusError::Core(ConsensusCoreError::TimeTooOld {
                timestamp: params.genesis.timestamp,
                past_median_time: params.genesis.timestamp,
            }))
        );
    }

    #[test]
    fn rejects_invalid_bits_daa_score_mergeset_limit_and_parents_by_level() {
        let mut params = MAINNET_PARAMS;
        params.genesis.bits = TEST_BITS;
        params.genesis.hash = Header::from(&params.genesis).hash;
        // Shrink mergeset_size_limit to 1 so a 2-block mergeset is rejected deterministically.
        params.mergeset_size_limit = 1;
        let engine = ConsensusEngine::new(params.clone(), MemoryStore::new()).expect("engine");
        let pad = engine.epoch_scratchpad(engine.epoch_seed()).expect("pad");
        let genesis = params.genesis.hash;
        let hp = HeaderProcessor::new(engine.storage(), engine.params());

        // 1. Invalid parents_by_level (empty superblock level).
        let bad_pbl = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![genesis], vec![]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            params.genesis.timestamp + 1_000,
            TEST_BITS,
            0,
            1,
            calc_work(params.genesis.bits),
            1,
            Hash::ZERO,
        );
        assert_eq!(
            validate_parents_by_level(&bad_pbl, &params),
            Err(ConsensusError::Core(ConsensusCoreError::Block(
                BlockError::InvalidParentsByLevel
            )))
        );

        // 2. Forged DAA score at depth 1 (< min_difficulty_window_len) MUST be rejected by validate_header_stage.
        let bad_daa_hdr = mine_hdr(
            Arc::clone(&pad),
            Header::new_finalized(
                BLOCK_VERSION,
                vec![vec![genesis]],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                params.genesis.timestamp + 1_000,
                TEST_BITS,
                0,
                999, // wrong daa_score (expected genesis.daa_score + 1)
                calc_work(params.genesis.bits),
                1,
                Hash::ZERO,
            ),
        );
        assert_eq!(
            hp.validate_header_stage(&bad_daa_hdr, Arc::clone(&pad)),
            Err(ConsensusError::Core(ConsensusCoreError::Block(
                BlockError::InvalidDaaScore {
                    got: 999,
                    expected: params.genesis.daa_score + 1,
                }
            )))
        );

        // 3. Correct DAA score but wrong difficulty bits at depth 1.
        let bad_bits_hdr = Header::new_finalized(
            BLOCK_VERSION,
            vec![vec![genesis]],
            Hash::ZERO,
            Hash::ZERO,
            Hash::ZERO,
            params.genesis.timestamp + 1_000,
            MAINNET_PARAMS.genesis.bits, // wrong bits (expected TEST_BITS)
            0,
            params.genesis.daa_score + 1,
            calc_work(params.genesis.bits),
            1,
            Hash::ZERO,
        );
        let dummy_gd = GhostdagData::new_with_selected_parent(genesis, params.ghostdag_k);
        assert_eq!(
            hp.validate_header_daa_and_bits(&bad_bits_hdr, &dummy_gd),
            Err(ConsensusError::Core(ConsensusCoreError::Block(
                BlockError::InvalidDifficultyBits {
                    got: MAINNET_PARAMS.genesis.bits,
                    expected: TEST_BITS,
                }
            )))
        );

        // 4. blue_score and blue_work mismatch return specific errors (not InvalidHeaderHash).
        let bad_blue_score = mine_hdr(
            Arc::clone(&pad),
            Header::new_finalized(
                BLOCK_VERSION,
                vec![vec![genesis]],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                params.genesis.timestamp + 1_000,
                TEST_BITS,
                0,
                params.genesis.daa_score + 1,
                calc_work(params.genesis.bits),
                99, // wrong blue_score
                Hash::ZERO,
            ),
        );
        assert_eq!(
            hp.validate_header_stage(&bad_blue_score, Arc::clone(&pad)),
            Err(ConsensusError::Core(ConsensusCoreError::Block(
                BlockError::InvalidBlueScore {
                    got: 99,
                    expected: 1,
                }
            )))
        );
        let bad_blue_work = mine_hdr(
            Arc::clone(&pad),
            Header::new_finalized(
                BLOCK_VERSION,
                vec![vec![genesis]],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                params.genesis.timestamp + 1_000,
                TEST_BITS,
                0,
                params.genesis.daa_score + 1,
                calc_work(params.genesis.bits) + 1_u64,
                1,
                Hash::ZERO,
            ),
        );
        assert_eq!(
            hp.validate_header_stage(&bad_blue_work, Arc::clone(&pad)),
            Err(ConsensusError::Core(ConsensusCoreError::Block(
                BlockError::InvalidBlueWork {
                    got: calc_work(params.genesis.bits) + 1_u64,
                    expected: calc_work(params.genesis.bits),
                }
            )))
        );

        // 5. Mergeset size limit exceeded (two parallel children of genesis merged by a third header).
        let p1 = mine_hdr(
            Arc::clone(&pad),
            Header::new_finalized(
                BLOCK_VERSION,
                vec![vec![genesis]],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                params.genesis.timestamp + 1_000,
                TEST_BITS,
                0,
                params.genesis.daa_score + 1,
                calc_work(params.genesis.bits),
                1,
                Hash::ZERO,
            ),
        );
        let p2 = mine_hdr(
            Arc::clone(&pad),
            Header::new_finalized(
                BLOCK_VERSION,
                vec![vec![genesis]],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                params.genesis.timestamp + 2_000,
                TEST_BITS,
                0,
                params.genesis.daa_score + 1,
                calc_work(params.genesis.bits),
                1,
                Hash::ZERO,
            ),
        );
        let gd1 = hp.process_header(&p1, Arc::clone(&pad)).expect("p1");
        let _gd2 = hp.process_header(&p2, Arc::clone(&pad)).expect("p2");
        let merge_hdr = mine_hdr(
            Arc::clone(&pad),
            Header::new_finalized(
                BLOCK_VERSION,
                vec![vec![p1.hash, p2.hash]],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                params.genesis.timestamp + 3_000,
                TEST_BITS,
                0,
                params.genesis.daa_score + 2,
                gd1.blue_work + calc_work(TEST_BITS),
                2,
                Hash::ZERO,
            ),
        );
        assert_eq!(
            hp.validate_header_stage(&merge_hdr, Arc::clone(&pad)),
            Err(ConsensusError::Core(ConsensusCoreError::Block(
                BlockError::MergesetSizeLimitExceeded { actual: 2, max: 1 }
            )))
        );

        // 6. Descendant of StatusInvalid parent MUST be rejected in pre_pow_validation.
        engine
            .storage()
            .statuses
            .set(p2.hash, BlockStatus::StatusInvalid)
            .expect("mark p2 invalid");
        let child_of_invalid = mine_hdr(
            Arc::clone(&pad),
            Header::new_finalized(
                BLOCK_VERSION,
                vec![vec![p2.hash]],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                params.genesis.timestamp + 4_000,
                TEST_BITS,
                0,
                params.genesis.daa_score + 2,
                calc_work(params.genesis.bits) + calc_work(TEST_BITS),
                2,
                Hash::ZERO,
            ),
        );
        assert_eq!(
            hp.validate_header_stage(&child_of_invalid, pad),
            Err(ConsensusError::Core(ConsensusCoreError::Block(
                BlockError::InvalidParent(p2.hash)
            )))
        );
    }
}
