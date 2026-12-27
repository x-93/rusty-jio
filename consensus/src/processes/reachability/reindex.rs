//! Reachability interval tree reindexing when local interval slack is exhausted.
//!
//! Uses explicit heap stacks (iterative post-order & pre-order) so arbitrarily deep
//! BlockDAG chains (thousands or millions of blocks) never overflow the call stack.
//! Preserves relative left-to-right DFS order of all children so every
//! `future_covering_set` across the entire DAG remains strictly sorted and disjoint
//! without rewriting non-tree edges.

use std::collections::{HashMap, HashSet};

use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_hashes::Hash;

use crate::model::stores::reachability::DbReachabilityStore;
use crate::processes::reachability::interval::Interval;

/// Recomputes proportional intervals across the subtree rooted at `root`,
/// preserving parent-contains-child invariants while freeing slack for new children.
pub fn reindex_intervals<S: KeyValueStore>(
    store: &DbReachabilityStore<S>,
    root: Hash,
) -> Result<(), DbError> {
    reindex_intervals_for(store, root, None)
}

/// Recomputes proportional intervals across `root`, reserving tail slack on
/// `target_parent` (if it already has children) so a new sibling child can be attached.
pub fn reindex_intervals_for<S: KeyValueStore>(
    store: &DbReachabilityStore<S>,
    root: Hash,
    target_parent: Option<Hash>,
) -> Result<(), DbError> {
    let root_data = store.get_data(root)?.ok_or(DbError::KeyNotFound)?;
    let root_interval = root_data.interval;

    let mut sizes: HashMap<Hash, u64> = HashMap::new();
    let total_nodes = count_subtree_sizes_iterative(store, root, &mut sizes)?;
    if total_nodes == 0 || root_interval.size() < total_nodes {
        return Err(DbError::Backend(String::from(
            "insufficient interval space to reindex subtree",
        )));
    }

    let target_path = build_target_path(store, root, target_parent)?;
    assign_intervals_iterative(
        store,
        root,
        root_interval,
        &sizes,
        target_parent,
        &target_path,
    )
}

/// Attempts a bounded reindex of the subtree rooted at `root` with enough room
/// to attach one additional child under `target_parent`.
///
/// Returns `Ok(false)` without mutating the store if `target_parent` is not
/// contained in `subtree(root)` or if `root.interval` lacks capacity for
/// `subtree_size(root) + 1`.
pub fn try_reindex_for_new_child<S: KeyValueStore>(
    store: &DbReachabilityStore<S>,
    root: Hash,
    target_parent: Hash,
) -> Result<bool, DbError> {
    let root_data = store.get_data(root)?.ok_or(DbError::KeyNotFound)?;
    let root_interval = root_data.interval;

    let mut sizes: HashMap<Hash, u64> = HashMap::new();
    let total_nodes = count_subtree_sizes_iterative(store, root, &mut sizes)?;
    if total_nodes == 0
        || !sizes.contains_key(&target_parent)
        || root_interval.size() < total_nodes.saturating_add(1)
    {
        return Ok(false);
    }

    let target_path = build_target_path(store, root, Some(target_parent))?;
    assign_intervals_iterative(
        store,
        root,
        root_interval,
        &sizes,
        Some(target_parent),
        &target_path,
    )?;
    Ok(true)
}

fn build_target_path<S: KeyValueStore>(
    store: &DbReachabilityStore<S>,
    root: Hash,
    target_parent: Option<Hash>,
) -> Result<HashSet<Hash>, DbError> {
    let mut path = HashSet::new();
    let Some(mut cur) = target_parent else {
        return Ok(path);
    };
    while cur != Hash::ZERO {
        if !path.insert(cur) {
            return Err(DbError::Backend(String::from(
                "cycle detected along reachability target path",
            )));
        }
        if cur == root {
            break;
        }
        cur = match store.get_data(cur)? {
            Some(data) => data.parent,
            None => break,
        };
    }
    Ok(path)
}

fn checked_size(sizes: &HashMap<Hash, u64>, node: Hash) -> Result<u64, DbError> {
    sizes.get(&node).copied().ok_or_else(|| {
        DbError::Backend(format!("missing subtree size for reachability node {node}"))
    })
}

fn count_subtree_sizes_iterative<S: KeyValueStore>(
    store: &DbReachabilityStore<S>,
    root: Hash,
    sizes: &mut HashMap<Hash, u64>,
) -> Result<u64, DbError> {
    // Explicit post-order stack: `(node, visited_children)`.
    let mut stack: Vec<(Hash, bool)> = vec![(root, false)];
    let mut entered: HashSet<Hash> = HashSet::new();

    while let Some((node, visited)) = stack.pop() {
        let data = store.get_data(node)?.ok_or(DbError::KeyNotFound)?;
        if visited || data.children.is_empty() {
            let mut sum = 1_u64;
            for &child in &data.children {
                sum = sum.saturating_add(checked_size(sizes, child)?);
            }
            sizes.insert(node, sum);
        } else {
            if !entered.insert(node) {
                return Err(DbError::Backend(format!(
                    "cycle or duplicate child detected at reachability node {node}"
                )));
            }
            stack.push((node, true));
            for &child in &data.children {
                if entered.contains(&child) {
                    return Err(DbError::Backend(format!(
                        "cycle or duplicate child detected at reachability child {child}"
                    )));
                }
                stack.push((child, false));
            }
        }
    }
    checked_size(sizes, root)
}

fn assign_intervals_iterative<S: KeyValueStore>(
    store: &DbReachabilityStore<S>,
    root: Hash,
    root_interval: Interval,
    sizes: &HashMap<Hash, u64>,
    target_parent: Option<Hash>,
    target_path: &HashSet<Hash>,
) -> Result<(), DbError> {
    let mut stack: Vec<(Hash, Interval)> = vec![(root, root_interval)];
    while let Some((node, interval)) = stack.pop() {
        let mut data = store.get(node)?.ok_or(DbError::KeyNotFound)?;
        data.interval = interval;
        store.insert(node, &data)?;

        if data.children.is_empty() {
            continue;
        }

        let total_span = interval.size().saturating_sub(1);
        let mut total_child_weight = 0_u64;
        for &child in &data.children {
            total_child_weight = total_child_weight.saturating_add(checked_size(sizes, child)?);
        }
        let slack = total_span.saturating_sub(total_child_weight);
        // Only reserve tail slack at `target_parent` (when it already has children)
        // so it can attach a new parallel sibling child; ancestor nodes pass full slack down.
        let children_slack = if target_parent == Some(node) && slack > 0 {
            slack.saturating_sub((slack / 2).max(1))
        } else {
            slack
        };

        let mut cursor = interval.start;
        let count = data.children.len();
        let path_child = data
            .children
            .iter()
            .copied()
            .find(|c| target_path.contains(c));
        let path_reserve = if path_child.is_some() && count > 1 && children_slack >= 1 {
            let other_reserve = ((count as u64).saturating_sub(1)).min(children_slack / 2);
            children_slack.saturating_sub(other_reserve)
        } else {
            0
        };
        let other_slack = children_slack.saturating_sub(path_reserve);
        let mut other_weight = 0_u64;
        let last_other_idx = data
            .children
            .iter()
            .rposition(|&c| Some(c) != path_child);
        for &child in &data.children {
            if Some(child) != path_child {
                other_weight = other_weight.saturating_add(checked_size(sizes, child)?);
            }
        }
        let mut distributed_other = 0_u64;

        for (idx, &child) in data.children.iter().enumerate() {
            let weight = checked_size(sizes, child)?;
            let extra = if Some(child) == path_child {
                if count == 1 {
                    children_slack
                } else {
                    path_reserve
                }
            } else if idx + 1 == count && path_child.is_none() {
                children_slack.saturating_sub(distributed_other)
            } else if other_weight > 0 {
                if Some(idx) == last_other_idx {
                    other_slack.saturating_sub(distributed_other)
                } else {
                    let share =
                        (other_slack as u128 * weight as u128 / other_weight as u128) as u64;
                    distributed_other = distributed_other.saturating_add(share);
                    share
                }
            } else {
                0
            };

            let child_span = weight.saturating_add(extra);
            let end = cursor.saturating_add(child_span.saturating_sub(1));
            stack.push((child, Interval::new(cursor, end)));
            cursor = end.saturating_add(1);
        }
    }
    Ok(())
}
