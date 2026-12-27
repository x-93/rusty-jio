use std::sync::Arc;

use jio_consensus_core::{
    BlockHashMap, BlueWorkType, HashMapCustomHasher,
    blockhash::{self, BlockHashExtensions, BlockHashes},
    errors::{consensus::ConsensusCoreError, traversal::TraversalError},
};
use jio_hashes::Hash;
use jio_utils::refs::Refs;

use crate::{
    errors::ConsensusError,
    model::{
        services::reachability::ReachabilityService,
        stores::{
            ghostdag::{GhostdagData, GhostdagStoreReader, HashKTypeMap, KType},
            headers::HeaderStoreReader,
            relations::RelationsStoreReader,
        },
    },
    processes::difficulty::calc_work,
};

use super::ordering::*;

#[derive(Clone)]
pub struct GhostdagManager<
    T: GhostdagStoreReader,
    S: RelationsStoreReader,
    U: ReachabilityService,
    V: HeaderStoreReader,
> {
    genesis_hash: Hash,
    pub(super) k: KType,
    pub(super) ghostdag_store: Arc<T>,
    pub(super) relations_store: S,
    pub(super) headers_store: Arc<V>,
    pub(super) reachability_service: U,
}

impl<T: GhostdagStoreReader, S: RelationsStoreReader, U: ReachabilityService, V: HeaderStoreReader>
    GhostdagManager<T, S, U, V>
{
    pub fn new(
        genesis_hash: Hash,
        k: KType,
        ghostdag_store: Arc<T>,
        relations_store: S,
        headers_store: Arc<V>,
        reachability_service: U,
    ) -> Self {
        Self {
            genesis_hash,
            k,
            ghostdag_store,
            relations_store,
            reachability_service,
            headers_store,
        }
    }

    pub fn genesis_ghostdag_data(&self) -> GhostdagData {
        GhostdagData::new(
            0,
            Default::default(),
            blockhash::ORIGIN,
            BlockHashes::new(Vec::new()),
            BlockHashes::new(Vec::new()),
            HashKTypeMap::new(BlockHashMap::new()),
        )
    }

    pub fn origin_ghostdag_data(&self) -> Arc<GhostdagData> {
        Arc::new(GhostdagData::new(
            0,
            Default::default(),
            0.into(),
            BlockHashes::new(Vec::new()),
            BlockHashes::new(Vec::new()),
            HashKTypeMap::new(BlockHashMap::new()),
        ))
    }

    pub fn find_selected_parent(
        &self,
        parents: impl IntoIterator<Item = Hash>,
    ) -> Result<Hash, ConsensusError> {
        let mut best: Option<SortableBlock> = None;
        for parent in parents {
            let candidate = SortableBlock {
                hash: parent,
                blue_work: self.ghostdag_store.get_blue_work(parent)?,
            };
            if best.as_ref().is_none_or(|cur| candidate > *cur) {
                best = Some(candidate);
            }
        }
        best.map(|b| b.hash)
            .ok_or_else(|| ConsensusCoreError::MissingParents.into())
    }

    /// Runs the GHOSTDAG protocol and calculates the block GhostdagData by the given parents.
    /// The function calculates mergeset blues by iterating over the blocks in
    /// the anticone of the new block selected parent (which is the parent with the
    /// highest blue work) and adds any block to the blue set if by adding
    /// it these conditions will not be violated:
    ///
    /// 1) |anticone-of-candidate-block ∩ blue-set-of-new-block| ≤ K
    ///
    /// 2) For every blue block in blue-set-of-new-block:
    ///    |(anticone-of-blue-block ∩ blue-set-new-block) ∪ {candidate-block}| ≤ K.
    ///    We validate this condition by maintaining a map blues_anticone_sizes for
    ///    each block which holds all the blue anticone sizes that were affected by
    ///    the new added blue blocks.
    ///    So to find out what is |anticone-of-blue ∩ blue-set-of-new-block| we just iterate in
    ///    the selected parent chain of the new block until we find an existing entry in
    ///    blues_anticone_sizes.
    ///
    /// For further details see the article https://eprint.iacr.org/2018/104.pdf
    pub fn ghostdag(
        &self,
        parents: &[Hash],
        mergeset_size_limit: Option<u64>,
    ) -> Result<GhostdagData, ConsensusError> {
        if parents.is_empty() {
            return Err(ConsensusCoreError::MissingParents.into());
        }

        // Run the GHOSTDAG parent selection algorithm
        let selected_parent = self.find_selected_parent(parents.iter().copied())?;
        // Initialize new GHOSTDAG block data with the selected parent
        let mut new_block_data = GhostdagData::new_with_selected_parent(selected_parent, self.k);
        // Get the mergeset in consensus-agreed topological order (topological here means forward in time from blocks to children)
        let ordered_mergeset = self.ordered_mergeset_without_selected_parent(
            selected_parent,
            parents,
            mergeset_size_limit,
        )?;

        for blue_candidate in ordered_mergeset.iter().copied() {
            let coloring = self.check_blue_candidate(&new_block_data, blue_candidate)?;

            if let ColoringOutput::Blue(blue_anticone_size, blues_anticone_sizes) = coloring {
                // No k-cluster violation found, we can now set the candidate block as blue
                new_block_data.add_blue(blue_candidate, blue_anticone_size, &blues_anticone_sizes);
            } else {
                new_block_data.add_red(blue_candidate);
            }
        }

        let blue_score = self
            .ghostdag_store
            .get_blue_score(selected_parent)?
            .saturating_add(new_block_data.mergeset_blues.len() as u64);

        let mut added_blue_work = BlueWorkType::from(0_u64);
        for &hash in new_block_data.mergeset_blues.iter() {
            if !hash.is_origin() {
                let bits = self.headers_store.get_bits(hash)?;
                let (sum, overflow) = added_blue_work.overflowing_add(calc_work(bits));
                added_blue_work = if overflow { BlueWorkType::MAX } else { sum };
            }
        }

        let sp_work = self.ghostdag_store.get_blue_work(selected_parent)?;
        let (blue_work, overflow) = sp_work.overflowing_add(added_blue_work);
        let blue_work = if overflow {
            BlueWorkType::MAX
        } else {
            blue_work
        };
        new_block_data.finalize_score_and_work(blue_score, blue_work);

        Ok(new_block_data)
    }

    fn check_blue_candidate_with_chain_block(
        &self,
        new_block_data: &GhostdagData,
        chain_block: &ChainBlock,
        blue_candidate: Hash,
        candidate_blues_anticone_sizes: &mut BlockHashMap<KType>,
        candidate_blue_anticone_size: &mut KType,
    ) -> Result<ColoringState, ConsensusError> {
        // If blue_candidate is in the future of chain_block, it means
        // that all remaining blues are in the past of chain_block and thus
        // in the past of blue_candidate. In this case we know for sure that
        // the anticone of blue_candidate will not exceed K, and we can mark
        // it as blue.
        //
        // The new block is always in the future of blue_candidate, so there's
        // no point in checking it.

        // We check if chain_block is not the new block by checking if it has a hash.
        if let Some(hash) = chain_block.hash
            && self
                .reachability_service
                .is_dag_ancestor_of(hash, blue_candidate)?
        {
            return Ok(ColoringState::Blue);
        }

        for &block in chain_block.data.mergeset_blues.iter() {
            // Skip blocks that exist in the past of blue_candidate.
            if self
                .reachability_service
                .is_dag_ancestor_of(block, blue_candidate)?
            {
                continue;
            }

            let anticone_size = self.blue_anticone_size(block, new_block_data)?;
            candidate_blues_anticone_sizes.insert(block, anticone_size);

            *candidate_blue_anticone_size = candidate_blue_anticone_size.saturating_add(1);
            if *candidate_blue_anticone_size > self.k || anticone_size == self.k {
                // k-cluster violation: either candidate's blue anticone exceeded k, or a blue
                // block in candidate's anticone already has k blue blocks in its own anticone.
                return Ok(ColoringState::Red);
            }

            // Sanity check that a blue block's blue anticone is not already larger than K.
            debug_assert!(anticone_size <= self.k, "found blue anticone larger than K");
        }

        Ok(ColoringState::Pending)
    }

    /// Returns the blue anticone size of `block` from the worldview of `context`.
    /// Expects `block` to be in the blue set of `context`
    fn blue_anticone_size(
        &self,
        block: Hash,
        context: &GhostdagData,
    ) -> Result<KType, ConsensusError> {
        let mut current_blues_anticone_sizes = Arc::clone(&context.blues_anticone_sizes);
        let mut current_selected_parent = context.selected_parent;
        loop {
            if let Some(size) = current_blues_anticone_sizes.get(&block) {
                return Ok(*size);
            }

            if current_selected_parent == self.genesis_hash
                || current_selected_parent == blockhash::ORIGIN
            {
                return Err(ConsensusCoreError::from(TraversalError::MissingBlock(block)).into());
            }

            current_blues_anticone_sizes = self
                .ghostdag_store
                .get_blues_anticone_sizes(current_selected_parent)?;
            let next_sp = self
                .ghostdag_store
                .get_selected_parent(current_selected_parent)?;
            if next_sp == current_selected_parent {
                return Err(ConsensusCoreError::from(TraversalError::CyclicDagDetected(
                    current_selected_parent,
                ))
                .into());
            }
            current_selected_parent = next_sp;
        }
    }

    fn check_blue_candidate(
        &self,
        new_block_data: &GhostdagData,
        blue_candidate: Hash,
    ) -> Result<ColoringOutput, ConsensusError> {
        // The maximum length of new_block_data.mergeset_blues can be K+1 because
        // it contains the selected parent.
        if new_block_data.mergeset_blues.len() as KType == self.k + 1 {
            return Ok(ColoringOutput::Red);
        }

        let mut candidate_blues_anticone_sizes: BlockHashMap<KType> =
            BlockHashMap::with_capacity(self.k as usize);
        // Iterate over all blocks in the blue past of the new block that are not in the past
        // of blue_candidate, and check for each one of them if blue_candidate potentially
        // enlarges their blue anticone to be over K, or that they enlarge the blue anticone
        // of blue_candidate to be over K.
        let mut chain_block = ChainBlock {
            hash: None,
            data: new_block_data.into(),
        };
        let mut candidate_blue_anticone_size: KType = 0;

        loop {
            let state = self.check_blue_candidate_with_chain_block(
                new_block_data,
                &chain_block,
                blue_candidate,
                &mut candidate_blues_anticone_sizes,
                &mut candidate_blue_anticone_size,
            )?;

            match state {
                ColoringState::Blue => {
                    return Ok(ColoringOutput::Blue(
                        candidate_blue_anticone_size,
                        candidate_blues_anticone_sizes,
                    ));
                }
                ColoringState::Red => return Ok(ColoringOutput::Red),
                ColoringState::Pending => (), // continue looping
            }

            let next_sp = chain_block.data.selected_parent;
            if next_sp == blockhash::ORIGIN {
                return Err(
                    ConsensusCoreError::from(TraversalError::MissingBlock(blue_candidate)).into(),
                );
            }
            chain_block = ChainBlock {
                hash: Some(next_sp),
                data: self.ghostdag_store.get_data(next_sp)?.into(),
            }
        }
    }
}

/// Chain block with attached ghostdag data
struct ChainBlock<'a> {
    hash: Option<Hash>, // if set to `None`, signals being the new block
    data: Refs<'a, GhostdagData>,
}

/// Represents the intermediate GHOSTDAG coloring state for the current candidate
enum ColoringState {
    Blue,
    Red,
    Pending,
}

/// Represents the final output of GHOSTDAG coloring for the current candidate
enum ColoringOutput {
    Blue(KType, BlockHashMap<KType>), // (blue anticone size, map of blue anticone sizes for each affected blue)
    Red,
}
