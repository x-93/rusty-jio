//! Reachability interval tree reindexing when local interval slack is exhausted.

use std::collections::HashMap;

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
    let root_data = store.get(root)?.ok_or(DbError::KeyNotFound)?;
    let root_interval = root_data.interval;

    let mut sizes: HashMap<Hash, u64> = HashMap::new();
    let total_nodes = count_subtree_sizes(store, root, &mut sizes)?;
    if total_nodes == 0 || root_interval.size() < total_nodes {
        return Err(DbError::Backend(String::from(
            "insufficient interval space to reindex subtree",
        )));
    }

    assign_intervals(store, root, root_interval, &sizes)
}

fn count_subtree_sizes<S: KeyValueStore>(
    store: &DbReachabilityStore<S>,
    node: Hash,
    sizes: &mut HashMap<Hash, u64>,
) -> Result<u64, DbError> {
    let data = store.get(node)?.ok_or(DbError::KeyNotFound)?;
    let mut sum = 1_u64;
    for &child in &data.children {
        sum = sum.saturating_add(count_subtree_sizes(store, child, sizes)?);
    }
    sizes.insert(node, sum);
    Ok(sum)
}

fn assign_intervals<S: KeyValueStore>(
    store: &DbReachabilityStore<S>,
    node: Hash,
    interval: Interval,
    sizes: &HashMap<Hash, u64>,
) -> Result<(), DbError> {
    let mut data = store.get(node)?.ok_or(DbError::KeyNotFound)?;
    data.interval = interval;
    store.insert(node, &data)?;

    if data.children.is_empty() {
        return Ok(());
    }

    let total_span = interval.size().saturating_sub(1);
    let total_child_weight: u64 = data
        .children
        .iter()
        .map(|c| *sizes.get(c).unwrap_or(&1))
        .sum();
    let slack = total_span.saturating_sub(total_child_weight);

    let mut cursor = interval.start;
    let count = data.children.len();
    for (idx, &child) in data.children.iter().enumerate() {
        let weight = *sizes.get(&child).unwrap_or(&1);
        let extra = if idx + 1 == count {
            // Give remaining slack to the last (newest/active) child tip.
            slack.saturating_sub(
                data.children[..idx]
                    .iter()
                    .map(|c| {
                        let w = *sizes.get(c).unwrap_or(&1);
                        (slack as u128 * w as u128 / total_child_weight.max(1) as u128) as u64
                    })
                    .sum::<u64>(),
            )
        } else {
            (slack as u128 * weight as u128 / total_child_weight.max(1) as u128) as u64
        };
        let child_span = weight.saturating_add(extra);
        let child_interval = Interval::new(cursor, cursor + child_span - 1);
        cursor += child_span;
        assign_intervals(store, child, child_interval, sizes)?;
    }

    Ok(())
}
