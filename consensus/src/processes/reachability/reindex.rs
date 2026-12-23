//! Reachability interval tree reindexing when local interval slack is exhausted.
//!
//! Uses explicit heap stacks (iterative post-order & pre-order) so arbitrarily deep
//! BlockDAG chains (thousands or millions of blocks) never overflow the call stack.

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
    let root_data = store.get(root)?.ok_or(DbError::KeyNotFound)?;
    let root_interval = root_data.interval;

    let mut sizes: HashMap<Hash, u64> = HashMap::new();
    let total_nodes = count_subtree_sizes_iterative(store, root, &mut sizes)?;
    if total_nodes == 0 || root_interval.size() < total_nodes {
        return Err(DbError::Backend(String::from(
            "insufficient interval space to reindex subtree",
        )));
    }

    let target_path = build_target_path(store, root, target_parent)?;
    assign_intervals_iterative(store, root, root_interval, &sizes, target_parent, &target_path)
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
        path.insert(cur);
        if cur == root {
            break;
        }
        cur = match store.get(cur)? {
            Some(data) => data.parent,
            None => break,
        };
    }
    Ok(path)
}

fn count_subtree_sizes_iterative<S: KeyValueStore>(
    store: &DbReachabilityStore<S>,
    root: Hash,
    sizes: &mut HashMap<Hash, u64>,
) -> Result<u64, DbError> {
    // Explicit post-order stack: `(node, visited_children)`.
    let mut stack: Vec<(Hash, bool)> = vec![(root, false)];
    while let Some((node, visited)) = stack.pop() {
        let data = store.get(node)?.ok_or(DbError::KeyNotFound)?;
        if visited || data.children.is_empty() {
            let mut sum = 1_u64;
            for &child in &data.children {
                sum = sum.saturating_add(*sizes.get(&child).unwrap_or(&1));
            }
            sizes.insert(node, sum);
        } else {
            stack.push((node, true));
            for &child in &data.children {
                stack.push((child, false));
            }
        }
    }
    Ok(*sizes.get(&root).unwrap_or(&0))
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
        let total_child_weight: u64 = data
            .children
            .iter()
            .map(|c| *sizes.get(c).unwrap_or(&1))
            .sum();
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
        let path_child = data.children.iter().copied().find(|c| target_path.contains(c));
        let path_reserve = if path_child.is_some() && count > 1 && children_slack >= 1 {
            let other_reserve = ((count as u64).saturating_sub(1)).min(children_slack / 2);
            children_slack.saturating_sub(other_reserve)
        } else {
            0
        };
        let other_slack = children_slack.saturating_sub(path_reserve);
        let other_weight: u64 = data
            .children
            .iter()
            .filter(|c| Some(**c) != path_child)
            .map(|c| *sizes.get(c).unwrap_or(&1))
            .sum();
        let mut distributed_other = 0_u64;

        for (idx, &child) in data.children.iter().enumerate() {
            let weight = *sizes.get(&child).unwrap_or(&1);
            let extra = if Some(child) == path_child {
                if count == 1 {
                    children_slack
                } else {
                    path_reserve
                }
            } else if idx + 1 == count && path_child.is_none() {
                children_slack.saturating_sub(distributed_other)
            } else if other_weight > 0 {
                let is_last_other = data.children[idx + 1..]
                    .iter()
                    .all(|c| Some(*c) == path_child);
                if is_last_other {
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
