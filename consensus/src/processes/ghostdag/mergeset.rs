use super::protocol::GhostdagManager;
use crate::errors::ConsensusError;
use crate::model::stores::ghostdag::GhostdagStoreReader;
use crate::model::stores::relations::RelationsStoreReader;
use crate::model::{
    services::reachability::ReachabilityService, stores::headers::HeaderStoreReader,
};
use jio_consensus_core::errors::block::BlockError;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::{BlockHashSet, HashMapCustomHasher};
use jio_hashes::Hash;
use std::collections::VecDeque;

pub fn unordered_mergeset_without_selected_parent<
    S: RelationsStoreReader + ?Sized,
    U: ReachabilityService + ?Sized,
>(
    relations: &S,
    reachability: &U,
    selected_parent: Hash,
    parents: &[Hash],
    mergeset_size_limit: Option<u64>,
) -> Result<BlockHashSet, ConsensusError> {
    let max_without_sp = mergeset_size_limit.map(|limit| limit.saturating_sub(1));
    if matches!(mergeset_size_limit, Some(0)) {
        return Err(ConsensusCoreError::from(BlockError::MergesetTooLarge {
            actual: 1,
            max: 0,
        })
        .into());
    }

    let mut queue: VecDeque<_> = parents
        .iter()
        .copied()
        .filter(|p| p != &selected_parent)
        .collect();
    let mut mergeset: BlockHashSet = queue.iter().copied().collect();
    if let (Some(limit), Some(max_wo)) = (mergeset_size_limit, max_without_sp)
        && (mergeset.len() as u64) > max_wo
    {
        return Err(ConsensusCoreError::from(BlockError::MergesetTooLarge {
            actual: mergeset.len().saturating_add(1),
            max: limit,
        })
        .into());
    }

    let mut past = BlockHashSet::new();

    while let Some(current) = queue.pop_front() {
        let current_parents = relations.get_parents(current)?;

        // For each parent of the current block we check whether it is in the past of the selected parent. If not,
        // we add it to the resulting merge-set and queue it for further processing.
        for parent in current_parents.iter() {
            if mergeset.contains(parent) || past.contains(parent) {
                continue;
            }

            if reachability.is_dag_ancestor_of(*parent, selected_parent)? {
                past.insert(*parent);
                continue;
            }

            mergeset.insert(*parent);
            if let (Some(limit), Some(max_wo)) = (mergeset_size_limit, max_without_sp)
                && (mergeset.len() as u64) > max_wo
            {
                return Err(ConsensusCoreError::from(BlockError::MergesetTooLarge {
                    actual: mergeset.len().saturating_add(1),
                    max: limit,
                })
                .into());
            }
            queue.push_back(*parent);
        }
    }

    Ok(mergeset)
}

impl<T: GhostdagStoreReader, S: RelationsStoreReader, U: ReachabilityService, V: HeaderStoreReader>
    GhostdagManager<T, S, U, V>
{
    pub fn ordered_mergeset_without_selected_parent(
        &self,
        selected_parent: Hash,
        parents: &[Hash],
        mergeset_size_limit: Option<u64>,
    ) -> Result<Vec<Hash>, ConsensusError> {
        let mergeset = self.unordered_mergeset_without_selected_parent(
            selected_parent,
            parents,
            mergeset_size_limit,
        )?;
        self.sort_blocks(mergeset)
    }

    pub fn unordered_mergeset_without_selected_parent(
        &self,
        selected_parent: Hash,
        parents: &[Hash],
        mergeset_size_limit: Option<u64>,
    ) -> Result<BlockHashSet, ConsensusError> {
        unordered_mergeset_without_selected_parent(
            &self.relations_store,
            &self.reachability_service,
            selected_parent,
            parents,
            mergeset_size_limit,
        )
    }
}
