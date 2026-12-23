//! Reachability tree, interval reindex, and DAG ancestor query unit tests.

use std::sync::Arc;

use jio_database::cache::CachePolicy;
use jio_database::db::MemoryStore;
use jio_hashes::Hash;

use crate::model::stores::reachability::{DbReachabilityStore, ReachabilityData};
use crate::processes::reachability::inquirer::{ReachabilityInquirer, is_dag_ancestor};
use crate::processes::reachability::interval::Interval;
use crate::processes::reachability::tree::ReachabilityTree;

#[test]
fn interval_containment_checks_ancestor() {
    let root = Interval { start: 1, end: 100 };
    let child = Interval { start: 10, end: 20 };
    let sibling = Interval { start: 21, end: 30 };

    assert!(is_dag_ancestor(root, child));
    assert!(!is_dag_ancestor(child, sibling));
}

#[test]
fn dag_reachability_tracks_chain_and_merge_ancestors() {
    let db = Arc::new(MemoryStore::new());
    let store = DbReachabilityStore::new(db, CachePolicy::default());
    let tree = ReachabilityTree::new(&store);
    let inquirer = ReachabilityInquirer::new(&store);

    let g = Hash::from_u64_word(1);
    let a = Hash::from_u64_word(2);
    let b = Hash::from_u64_word(3);
    let m = Hash::from_u64_word(4);

    tree.init_origin(g).expect("origin");
    tree.add_dag_block(a, g, &[]).expect("add a");
    tree.add_dag_block(b, g, &[]).expect("add b");
    // m selects a as selected parent, and merges b as a non-tree parent.
    tree.add_dag_block(m, a, &[b]).expect("add merge m");

    assert!(inquirer.is_chain_ancestor_of(g, m).expect("g->m"));
    assert!(inquirer.is_chain_ancestor_of(a, m).expect("a->m"));
    assert!(!inquirer.is_chain_ancestor_of(b, m).expect("b not chain->m"));
    assert!(inquirer.is_dag_ancestor_of(b, m).expect("b dag->m"));
    assert!(!inquirer.is_dag_ancestor_of(a, b).expect("a not->b"));
    assert!(!inquirer.is_dag_ancestor_of(m, a).expect("m not->a"));
}

#[test]
fn reachability_reindexes_cleanly_when_interval_slack_exhausted() {
    let db = Arc::new(MemoryStore::new());
    let store = DbReachabilityStore::new(db, CachePolicy::default());
    let tree = ReachabilityTree::new(&store);
    let inquirer = ReachabilityInquirer::new(&store);

    let root = Hash::from_u64_word(10);
    // Tiny root interval [1, 8] forces reindex after a few children.
    store
        .insert(
            root,
            &ReachabilityData {
                parent: Hash::ZERO,
                children: Vec::new(),
                interval: Interval::new(1, 20),
                height: 0,
                future_covering_set: Vec::new(),
            },
        )
        .expect("insert tight root");
    store.set_reindex_root(root).expect("set reindex root");

    let mut prev = root;
    let mut nodes = Vec::new();
    for i in 11_u64..16 {
        let h = Hash::from_u64_word(i);
        tree.add_dag_block(h, prev, &[]).expect("add child");
        nodes.push(h);
        prev = h;
    }

    for i in 0..nodes.len() {
        assert!(
            inquirer
                .is_chain_ancestor_of(root, nodes[i])
                .expect("root->node")
        );
        for j in (i + 1)..nodes.len() {
            assert!(
                inquirer
                    .is_chain_ancestor_of(nodes[i], nodes[j])
                    .expect("chain order preserved")
            );
        }
    }
}

#[test]
fn reachability_handles_1500_deep_chain_without_stack_overflow() {
    let store = Arc::new(MemoryStore::default());
    let reachability = DbReachabilityStore::new(store, CachePolicy::default());
    let tree = ReachabilityTree::new(&reachability);
    let inquirer = ReachabilityInquirer::new(&reachability);

    let genesis = Hash::from_u64_word(1);
    tree.init_origin(genesis).expect("origin");

    let mut prev = genesis;
    for i in 2_u64..=1_500 {
        let h = Hash::from_u64_word(i);
        tree.add_dag_block(h, prev, &[prev])
            .expect("add deep block");
        prev = h;
    }

    assert!(
        inquirer
            .is_chain_ancestor_of(genesis, Hash::from_u64_word(1_500))
            .expect("genesis->1500")
    );
    assert!(
        inquirer
            .is_chain_ancestor_of(Hash::from_u64_word(500), Hash::from_u64_word(1_500))
            .expect("500->1500")
    );
}
