//! Reachability tree, interval reindex, future covering set invariant,
//! and DAG ancestor query unit & property tests.

use std::sync::Arc;

use jio_consensus_core::config::constants::perf::DEFAULT_REINDEX_DEPTH;
use jio_database::cache::CachePolicy;
use jio_database::db::MemoryStore;
use jio_hashes::Hash;

#[path = "gen.rs"]
pub mod r#gen;

use crate::model::stores::reachability::{DbReachabilityStore, ReachabilityData};
use crate::processes::reachability::inquirer::{ReachabilityInquirer, is_dag_ancestor};
use crate::processes::reachability::interval::Interval;
use crate::processes::reachability::tests::r#gen::{DagOracle, generate_random_dag};
use crate::processes::reachability::tree::ReachabilityTree;

fn assert_fcs_invariants(store: &DbReachabilityStore<MemoryStore>, nodes: &[Hash]) {
    for &node in nodes {
        let data = store
            .get_data(node)
            .expect("get node")
            .expect("node exists");
        let fcs = &data.future_covering_set;
        let mut prev_interval: Option<Interval> = None;
        for &fc in fcs {
            let fc_data = store.get_data(fc).expect("get fc").expect("fc exists");
            let iv = fc_data.interval;
            assert!(!iv.is_empty(), "empty interval in fcs of {node}: {fc}");
            assert!(
                !data.interval.contains(iv),
                "chain descendant {fc} should not appear in fcs of {node}"
            );
            if let Some(prev) = prev_interval {
                assert!(
                    prev.end < iv.start,
                    "fcs of {node} not strictly sorted & disjoint: prev={prev:?}, cur={iv:?}"
                );
            }
            prev_interval = Some(iv);
        }
    }
}

fn assert_matches_oracle(inquirer: &ReachabilityInquirer<'_, MemoryStore>, oracle: &DagOracle) {
    let nodes = oracle.nodes();
    for &anc in nodes {
        for &desc in nodes {
            let expected = oracle.is_ancestor(anc, desc);
            let actual = inquirer
                .is_dag_ancestor_of(anc, desc)
                .expect("is_dag_ancestor_of");
            assert_eq!(
                actual, expected,
                "reachability mismatch for ancestor={anc}, descendant={desc}: actual={actual}, expected={expected}"
            );
        }
    }
}

#[test]
fn interval_containment_checks_ancestor() {
    let root = Interval { start: 1, end: 100 };
    let child = Interval { start: 10, end: 20 };
    let sibling = Interval { start: 21, end: 30 };

    assert!(is_dag_ancestor(root, child));
    assert!(!is_dag_ancestor(child, sibling));
    assert!(root.strictly_contains(child));
    assert!(!root.strictly_contains(root));
    assert!(root.overlaps(child));
    assert!(!child.overlaps(sibling));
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
    assert!(
        !inquirer
            .is_dag_ancestor_of(Hash::from_u64_word(999), m)
            .expect("missing anc")
    );
    assert!(
        !inquirer
            .is_dag_ancestor_of(g, Hash::from_u64_word(999))
            .expect("missing desc")
    );
    assert!(
        !inquirer
            .is_dag_ancestor_of(Hash::from_u64_word(999), Hash::from_u64_word(999))
            .expect("missing self")
    );
}

#[test]
fn multi_hop_indirect_chain_ancestor_through_merge_and_descendant() {
    // Topology:
    //   g -> a -> m -> d1 -> d2
    //   g -> chain_anc1 -> chain_anc2 -> other_parent
    //                                     \-> m (other_parents = [other_parent])
    let db = Arc::new(MemoryStore::new());
    let store = DbReachabilityStore::new(db, CachePolicy::default());
    let tree = ReachabilityTree::new(&store);
    let inquirer = ReachabilityInquirer::new(&store);
    let mut oracle = DagOracle::new();

    let g = Hash::from_u64_word(1);
    let a = Hash::from_u64_word(2);
    let chain_anc1 = Hash::from_u64_word(3);
    let chain_anc2 = Hash::from_u64_word(4);
    let other_parent = Hash::from_u64_word(5);
    let m = Hash::from_u64_word(6);
    let d1 = Hash::from_u64_word(7);
    let d2 = Hash::from_u64_word(8);

    tree.init_origin(g).expect("origin");
    oracle.add_node(g, &[]);
    tree.add_dag_block(a, g, &[]).expect("a");
    oracle.add_node(a, &[g]);
    tree.add_dag_block(chain_anc1, g, &[]).expect("chain_anc1");
    oracle.add_node(chain_anc1, &[g]);
    tree.add_dag_block(chain_anc2, chain_anc1, &[])
        .expect("chain_anc2");
    oracle.add_node(chain_anc2, &[chain_anc1]);
    tree.add_dag_block(other_parent, chain_anc2, &[])
        .expect("other_parent");
    oracle.add_node(other_parent, &[chain_anc2]);
    tree.add_dag_block(m, a, &[other_parent]).expect("m");
    oracle.add_node(m, &[a, other_parent]);
    tree.add_dag_block(d1, m, &[]).expect("d1");
    oracle.add_node(d1, &[m]);
    tree.add_dag_block(d2, d1, &[]).expect("d2");
    oracle.add_node(d2, &[d1]);

    assert!(
        inquirer
            .is_dag_ancestor_of(chain_anc1, m)
            .expect("chain_anc1->m")
    );
    assert!(
        inquirer
            .is_dag_ancestor_of(chain_anc1, d2)
            .expect("chain_anc1->d2")
    );
    assert!(
        inquirer
            .is_dag_ancestor_of(chain_anc2, d1)
            .expect("chain_anc2->d1")
    );
    assert!(
        !inquirer
            .is_dag_ancestor_of(a, chain_anc1)
            .expect("a not->chain_anc1")
    );
    assert!(
        !inquirer
            .is_dag_ancestor_of(d2, chain_anc1)
            .expect("d2 not->chain_anc1")
    );

    assert_fcs_invariants(&store, oracle.nodes());
    assert_matches_oracle(&inquirer, &oracle);
}

#[test]
fn multi_hop_diamond_with_indirect_non_tree_merge_edges() {
    // Topology (two consecutive non-tree merge hops):
    //   g -> x -> a -> m1 (other=[b]) -> d1
    //        \-> b  --/
    //        \-> c -> m2 (other=[m1]) -> d2
    //   Querying b -> m2 and b -> d2 requires transitive propagation through non-tree edge b -> m1!
    let db = Arc::new(MemoryStore::new());
    let store = DbReachabilityStore::new(db, CachePolicy::default());
    let tree = ReachabilityTree::new(&store);
    let inquirer = ReachabilityInquirer::new(&store);
    let mut oracle = DagOracle::new();

    let g = Hash::from_u64_word(1);
    let x = Hash::from_u64_word(2);
    let a = Hash::from_u64_word(3);
    let b = Hash::from_u64_word(4);
    let c = Hash::from_u64_word(5);
    let m1 = Hash::from_u64_word(6);
    let d1 = Hash::from_u64_word(7);
    let m2 = Hash::from_u64_word(8);
    let d2 = Hash::from_u64_word(9);

    tree.init_origin(g).expect("g");
    oracle.add_node(g, &[]);
    tree.add_dag_block(x, g, &[]).expect("x");
    oracle.add_node(x, &[g]);
    tree.add_dag_block(a, x, &[]).expect("a");
    oracle.add_node(a, &[x]);
    tree.add_dag_block(b, x, &[]).expect("b");
    oracle.add_node(b, &[x]);
    tree.add_dag_block(c, x, &[]).expect("c");
    oracle.add_node(c, &[x]);
    tree.add_dag_block(m1, a, &[b]).expect("m1");
    oracle.add_node(m1, &[a, b]);
    tree.add_dag_block(d1, m1, &[]).expect("d1");
    oracle.add_node(d1, &[m1]);
    tree.add_dag_block(m2, c, &[m1]).expect("m2");
    oracle.add_node(m2, &[c, m1]);
    tree.add_dag_block(d2, m2, &[]).expect("d2");
    oracle.add_node(d2, &[m2]);

    assert!(inquirer.is_dag_ancestor_of(b, m1).expect("b->m1"));
    assert!(inquirer.is_dag_ancestor_of(b, m2).expect("b->m2"));
    assert!(inquirer.is_dag_ancestor_of(b, d2).expect("b->d2"));
    assert!(inquirer.is_dag_ancestor_of(a, m2).expect("a->m2"));
    assert!(inquirer.is_dag_ancestor_of(a, d2).expect("a->d2"));
    assert!(!inquirer.is_dag_ancestor_of(d1, m2).expect("d1 not->m2"));
    assert!(!inquirer.is_dag_ancestor_of(m2, d1).expect("m2 not->d1"));

    assert_fcs_invariants(&store, oracle.nodes());
    assert_matches_oracle(&inquirer, &oracle);
}

#[test]
fn randomized_dags_match_ground_truth_oracle_and_preserve_fcs_invariants() {
    for &(seed, num_blocks, max_extra, window) in &[
        (1_u64, 60_usize, 2_usize, 12_usize),
        (42, 80, 3, 20),
        (1337, 90, 4, 30),
        (0xCAFE_BABE, 75, 3, 75),
    ] {
        let (genesis, edges) = generate_random_dag(seed, num_blocks, max_extra, window);

        // Mode 1: add_dag_block (direct other_parents only).
        let db1 = Arc::new(MemoryStore::new());
        let store1 = DbReachabilityStore::new(db1, CachePolicy::default());
        let tree1 = ReachabilityTree::new(&store1);
        let inq1 = ReachabilityInquirer::new(&store1);
        let mut oracle = DagOracle::new();

        tree1.init_origin(genesis).expect("init_origin");
        oracle.add_node(genesis, &[]);
        for (block, sp, other) in &edges {
            let mut all_parents = Vec::with_capacity(1 + other.len());
            all_parents.push(*sp);
            all_parents.extend_from_slice(other);
            tree1
                .add_dag_block(*block, *sp, other)
                .expect("add_dag_block");
            oracle.add_node(*block, &all_parents);
        }
        assert_fcs_invariants(&store1, oracle.nodes());
        assert_matches_oracle(&inq1, &oracle);

        // Mode 2: add_dag_block_with_mergeset (O(|mergeset| log |fcs|)).
        let db2 = Arc::new(MemoryStore::new());
        let store2 = DbReachabilityStore::new(db2, CachePolicy::default());
        let tree2 = ReachabilityTree::new(&store2);
        let inq2 = ReachabilityInquirer::new(&store2);
        let mut oracle2 = DagOracle::new();

        tree2.init_origin(genesis).expect("init_origin");
        oracle2.add_node(genesis, &[]);
        for (block, sp, other) in &edges {
            let mergeset = oracle2.compute_mergeset(*sp, other);
            let mut all_parents = Vec::with_capacity(1 + other.len());
            all_parents.push(*sp);
            all_parents.extend_from_slice(other);
            tree2
                .add_dag_block_with_mergeset(*block, *sp, &mergeset)
                .expect("add_dag_block_with_mergeset");
            oracle2.add_node(*block, &all_parents);
        }
        assert_fcs_invariants(&store2, oracle2.nodes());
        assert_matches_oracle(&inq2, &oracle2);
    }
}

#[test]
fn fcs_dominance_compaction_replaces_equal_start_and_subsumed_intervals() {
    let db = Arc::new(MemoryStore::new());
    let store = DbReachabilityStore::new(db, CachePolicy::default());
    let tree = ReachabilityTree::new(&store);
    let inq = ReachabilityInquirer::new(&store);

    let g = Hash::from_u64_word(1);
    let a = Hash::from_u64_word(2);
    let b = Hash::from_u64_word(3);
    let c = Hash::from_u64_word(4); // child of a, shares a.interval.start
    let d = Hash::from_u64_word(5); // child of c, shares a.interval.start
    let e = Hash::from_u64_word(6); // sibling child of a

    tree.init_origin(g).expect("origin");
    tree.add_dag_block(a, g, &[]).expect("a");
    tree.add_dag_block(b, g, &[]).expect("b");
    tree.add_dag_block(c, a, &[]).expect("c");
    tree.add_dag_block(d, c, &[]).expect("d");
    tree.add_dag_block(e, a, &[]).expect("e");

    let d_iv = store.get_data(d).expect("get d").expect("d").interval;
    let e_iv = store.get_data(e).expect("get e").expect("e").interval;
    let a_iv = store.get_data(a).expect("get a").expect("a").interval;
    assert_eq!(a_iv.start, d_iv.start);
    assert!(a_iv.contains(d_iv));
    assert!(a_iv.contains(e_iv));

    // Seed b's fcs with [m_d, m_e] by merging b into d and e.
    let m_d = Hash::from_u64_word(10);
    let m_e = Hash::from_u64_word(11);
    tree.add_dag_block(m_d, d, &[b]).expect("m_d");
    tree.add_dag_block(m_e, e, &[b]).expect("m_e");

    let b_fcs_before = store.get(b).expect("get b").expect("b").future_covering_set;
    assert_eq!(b_fcs_before, vec![m_d, m_e]);
    assert_fcs_invariants(&store, &[g, a, b, c, d, e, m_d, m_e]);

    // Adding a descendant m_d2 under d covered by d keeps b.fcs compacted at [d, e].
    let mut b_data = store.get(b).expect("get b").expect("b");
    b_data.future_covering_set = vec![d, e];
    store.insert(b, &b_data).expect("seed b fcs");
    assert_fcs_invariants(&store, &[b]);
    assert!(inq.is_dag_ancestor_of(b, d).expect("b->d"));
    assert!(inq.is_dag_ancestor_of(b, e).expect("b->e"));
    assert!(!inq.is_dag_ancestor_of(b, a).expect("b not->a"));

    let m_d2 = Hash::from_u64_word(12);
    tree.add_dag_block_with_mergeset(m_d2, d, &[b])
        .expect("m_d2");
    let b_fcs_after = store.get(b).expect("get b").expect("b").future_covering_set;
    assert_eq!(b_fcs_after, vec![d, e]);
    assert!(inq.is_dag_ancestor_of(b, m_d2).expect("b->m_d2"));
}

#[test]
fn reachability_reindexes_cleanly_when_interval_slack_exhausted() {
    let db = Arc::new(MemoryStore::new());
    let store = DbReachabilityStore::new(db, CachePolicy::default());
    let tree = ReachabilityTree::new(&store);
    let inquirer = ReachabilityInquirer::new(&store);

    let root = Hash::from_u64_word(10);
    // Tiny root interval [1, 20] forces reindex after a few children.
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
fn reindex_root_advances_on_deep_chain_and_preserves_all_queries() {
    let db = Arc::new(MemoryStore::new());
    let store = DbReachabilityStore::new(db, CachePolicy::default());
    let tree = ReachabilityTree::new(&store);
    let inquirer = ReachabilityInquirer::new(&store);

    let genesis = Hash::from_u64_word(1);
    tree.init_origin(genesis).expect("origin");
    assert_eq!(store.get_reindex_root().expect("rr"), Some(genesis));

    let total_blocks = 450_u64;
    let mut prev = genesis;
    for i in 2..=total_blocks {
        let h = Hash::from_u64_word(i);
        tree.add_dag_block(h, prev, &[prev]).expect("add block");
        prev = h;
    }

    let rr = store
        .get_reindex_root()
        .expect("get rr")
        .expect("rr exists");
    let rr_height = store
        .get_data(rr)
        .expect("get rr data")
        .expect("rr data")
        .height;
    assert_ne!(rr, genesis, "reindex_root must advance off genesis");
    assert!(
        rr_height >= (total_blocks - 1) - DEFAULT_REINDEX_DEPTH - 1,
        "expected reindex_root near tip - DEFAULT_REINDEX_DEPTH, got height {rr_height}"
    );

    // Ancestor queries across genesis, reindex_root, and tip must stay 100% accurate.
    assert!(inquirer.is_dag_ancestor_of(genesis, rr).expect("g->rr"));
    assert!(
        inquirer
            .is_dag_ancestor_of(rr, Hash::from_u64_word(total_blocks))
            .expect("rr->tip")
    );
    assert!(
        inquirer
            .is_dag_ancestor_of(genesis, Hash::from_u64_word(total_blocks))
            .expect("g->tip")
    );
    assert!(
        !inquirer
            .is_dag_ancestor_of(Hash::from_u64_word(total_blocks), genesis)
            .expect("tip not->g")
    );
    assert!(
        !inquirer
            .is_dag_ancestor_of(Hash::from_u64_word(total_blocks), rr)
            .expect("tip not->rr")
    );
}

#[test]
fn slack_exhaustion_on_tight_deep_chain_advances_reindex_root_bounded() {
    let db = Arc::new(MemoryStore::new());
    let store = DbReachabilityStore::new(db, CachePolicy::default());
    let tree = ReachabilityTree::new(&store);
    let inquirer = ReachabilityInquirer::new(&store);

    let root = Hash::from_u64_word(1);
    let total_blocks = 260_u64;
    // Tight root interval forces repeated slack exhaustion and bounded subtree reindexes.
    store
        .insert(
            root,
            &ReachabilityData {
                parent: Hash::ZERO,
                children: Vec::new(),
                interval: Interval::new(1, 320),
                height: 0,
                future_covering_set: Vec::new(),
            },
        )
        .expect("insert tight root");
    store.set_reindex_root(root).expect("set rr");

    let mut prev = root;
    for i in 2..=total_blocks {
        let h = Hash::from_u64_word(i);
        tree.add_dag_block(h, prev, &[]).expect("add tight block");
        prev = h;
    }

    let rr = store
        .get_reindex_root()
        .expect("get rr")
        .expect("rr exists");
    assert_ne!(
        rr, root,
        "reindex_root must move off root on tight deep chain"
    );

    for &low in &[1_u64, 50, 100, 150, 200] {
        for &high in &[low + 1, 250, total_blocks] {
            let l = Hash::from_u64_word(low);
            let h = Hash::from_u64_word(high);
            assert!(inquirer.is_dag_ancestor_of(l, h).expect("l->h"));
            assert!(!inquirer.is_dag_ancestor_of(h, l).expect("h not->l"));
        }
    }
}

#[test]
fn broken_parent_child_link_returns_error_instead_of_mutating() {
    let db = Arc::new(MemoryStore::new());
    let store = DbReachabilityStore::new(db, CachePolicy::default());
    let tree = ReachabilityTree::new(&store);

    let origin = Hash::from_u64_word(1);
    let orphan = Hash::from_u64_word(2);
    let child = Hash::from_u64_word(3);

    tree.init_origin(origin).expect("origin");
    // Insert `orphan` pointing to `origin`, but deliberately omit `orphan` from `origin.children`
    // and give `orphan` zero slack so escalation must detect the broken invariant.
    store
        .insert(
            orphan,
            &ReachabilityData {
                parent: origin,
                children: Vec::new(),
                interval: Interval::new(1, 1),
                height: 1,
                future_covering_set: Vec::new(),
            },
        )
        .expect("insert orphan");

    let err = tree.add_tree_child(orphan, child);
    assert!(err.is_err(), "broken parent-child link must return Err");
    let origin_data = store.get_data(origin).expect("get origin").expect("origin");
    assert!(
        !origin_data.children.contains(&orphan),
        "reindex must not silently mutate broken parent-child links"
    );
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
    let rr = reachability
        .get_reindex_root()
        .expect("get rr")
        .expect("rr exists");
    let rr_height = reachability
        .get_data(rr)
        .expect("get rr data")
        .expect("rr data")
        .height;
    assert_ne!(rr, genesis);
    assert!(rr_height >= 1_500 - 1 - DEFAULT_REINDEX_DEPTH - 1);
}
