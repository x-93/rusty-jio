//! GHOSTDAG mergeset collection (`past(parents) \ past(selected_parent)`).

use std::collections::{HashSet, VecDeque};

use jio_database::db::KeyValueStore;
use jio_hashes::Hash;

use crate::errors::ConsensusError;
use crate::model::stores::ghostdag::DbGhostdagStore;
use crate::model::stores::reachability::DbReachabilityStore;
use crate::model::stores::relations::DbRelationsStore;
use crate::processes::ghostdag::ordering::SortableBlock;
use crate::processes::reachability::inquirer::ReachabilityInquirer;

/// Maximum number of blocks allowed in a single mergeset to prevent quadratic coloring DoS.
const MAX_MERGESET_SIZE: usize = 2_048;

/// Collects the ordered mergeset for `parents` relative to `selected_parent`
/// (`(past(parents) ∪ parents) \ (past(selected_parent) ∪ {selected_parent})`).
pub fn collect_mergeset<S: KeyValueStore>(
    relations: &DbRelationsStore<S>,
    reachability: &DbReachabilityStore<S>,
    ghostdag: &DbGhostdagStore<S>,
    selected_parent: Hash,
    parents: &[Hash],
) -> Result<Vec<SortableBlock>, ConsensusError> {
    let inquirer = ReachabilityInquirer::new(reachability);
    let mut visited = HashSet::new();
    let mut queue = VecDeque::new();
    let mut mergeset = Vec::new();

    visited.insert(selected_parent);
    for &p in parents {
        if p == selected_parent || !visited.insert(p) {
            continue;
        }
        if !inquirer.is_dag_ancestor_of(p, selected_parent)? {
            queue.push_back(p);
        }
    }

    while let Some(block) = queue.pop_front() {
        if mergeset.len() >= MAX_MERGESET_SIZE {
            return Err(ConsensusError::Core(
                jio_consensus_core::errors::consensus::ConsensusCoreError::Block(
                    jio_consensus_core::errors::block::BlockError::TooManyParents {
                        actual: mergeset.len() + 1,
                        max: MAX_MERGESET_SIZE,
                    },
                ),
            ));
        }
        let data = ghostdag
            .get(block)?
            .ok_or(ConsensusError::MissingParent(block))?;
        mergeset.push(SortableBlock::new(block, data.blue_work));

        for parent in relations.get_parents(block)? {
            if !visited.insert(parent) {
                continue;
            }
            if !inquirer.is_dag_ancestor_of(parent, selected_parent)? {
                queue.push_back(parent);
            }
        }
    }

    mergeset.sort();
    Ok(mergeset)
}
