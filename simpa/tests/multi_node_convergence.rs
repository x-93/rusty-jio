//! Multi-node BlockDAG convergence, partition-heal, invalid-PoW isolation,
//! and wall-clock BPS / confirmation-latency simulation suite.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::{Duration, Instant};

use jio_addresses::{Address, Prefix};
use jio_consensus_core::block::Block;
use jio_consensus_core::network::{NetworkId, NetworkType};
use jio_daemon::{JiopadNode, NodeConfig};
use jio_hashes::Hash;

/// Deterministic LCG matching `jio-utils`'s simulation PRNG so test schedules
/// and shuffles are 100% reproducible without pulling extra crates.
#[derive(Debug, Clone)]
struct SimRng {
    state: u64,
}

impl SimRng {
    const fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        self.state
    }

    fn shuffle<T>(&mut self, slice: &mut [T]) {
        for i in (1..slice.len()).rev() {
            let j = (self.next_u64() as usize) % (i + 1);
            slice.swap(i, j);
        }
    }
}

fn miner_addr(node_idx: usize) -> String {
    let label = format!("simpa-node-{node_idx}");
    Address::from_pq_pubkey(Prefix::Testnet, 0x02, label.as_bytes()).encode()
}

fn percentile_ms(sorted: &[f64], pct: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * pct).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct NodeSnapshot {
    sink: Hash,
    utxo_commitment: Hash,
    blue_score: u64,
    blue_work: jio_consensus_core::BlueWorkType,
    tips: Vec<Hash>,
    selected_chain: Vec<Hash>,
}

/// Instantiates in-memory simnet node helpers without naming the transitive
/// `jio_database::MemoryStore` crate directly (keeping `simpa/Cargo.toml` untouched).
macro_rules! with_sim_helpers {
    ($nodes:ident, $genesis:ident, $mine:ident, $snapshot:ident, $assert_conv:ident, $deliver:ident) => {
        let $mine = |node: &JiopadNode<_>, addr: &str| -> (Hash, Block) {
            for _ in 0..100 {
                match node.mine_one_block(addr, 100_000) {
                    Ok(Some(hash)) => {
                        let block = node
                            .consensus_manager
                            .get_block(hash)
                            .expect("read mined block")
                            .expect("mined block must exist");
                        return (hash, block);
                    }
                    Ok(None) => {
                        panic!("failed to find easy simnet PoW nonce within 100_000 iterations")
                    }
                    Err(err) => {
                        let msg = err.to_string().to_ascii_lowercase();
                        if msg.contains("old")
                            || msg.contains("timestamp")
                            || msg.contains("median")
                        {
                            std::thread::sleep(Duration::from_millis(1));
                            continue;
                        }
                        panic!("unexpected mining error: {err}");
                    }
                }
            }
            panic!("exhausted PMT timestamp retries while mining block");
        };

        let $snapshot = |node: &JiopadNode<_>, genesis: Hash| -> NodeSnapshot {
            let engine = node.consensus_manager.engine();
            let vs = engine
                .get_virtual_state()
                .expect("read virtual state")
                .expect("virtual state must exist");
            let sink = vs.ghostdag_data.selected_parent;
            let mut tips = node.consensus_manager.get_tips().expect("read tips");
            tips.sort_unstable();

            let mut selected_chain = Vec::new();
            let mut visited = HashSet::new();
            let mut cur = sink;
            loop {
                assert!(
                    visited.insert(cur),
                    "cycle detected in virtual selected-parent chain at {cur}"
                );
                selected_chain.push(cur);
                if cur == genesis {
                    break;
                }
                let gd = engine
                    .ghostdag_data(&cur)
                    .expect("read ghostdag_data")
                    .unwrap_or_else(|| panic!("missing ghostdag_data for {cur}"));
                assert_ne!(
                    gd.selected_parent,
                    Hash::ZERO,
                    "selected-parent chain did not terminate at genesis {genesis}"
                );
                cur = gd.selected_parent;
            }

            NodeSnapshot {
                sink,
                utxo_commitment: vs.utxo_commitment,
                blue_score: vs.ghostdag_data.blue_score,
                blue_work: vs.ghostdag_data.blue_work,
                tips,
                selected_chain,
            }
        };

        let $assert_conv = |nodes: &[JiopadNode<_>], genesis: Hash| -> NodeSnapshot {
            assert!(!nodes.is_empty(), "need at least one node");
            let reference = $snapshot(&nodes[0], genesis);
            for (idx, node) in nodes.iter().enumerate().skip(1) {
                let snap = $snapshot(node, genesis);
                assert_eq!(
                    snap.sink, reference.sink,
                    "node {idx} sink diverged from node 0"
                );
                assert_eq!(
                    snap.utxo_commitment, reference.utxo_commitment,
                    "node {idx} utxo_commitment (LtHash) diverged from node 0"
                );
                assert_eq!(
                    snap.blue_score, reference.blue_score,
                    "node {idx} blue_score diverged from node 0"
                );
                assert_eq!(
                    snap.blue_work, reference.blue_work,
                    "node {idx} blue_work diverged from node 0"
                );
                assert_eq!(
                    snap.tips, reference.tips,
                    "node {idx} DAG tip set diverged from node 0"
                );
                assert_eq!(
                    snap.selected_chain, reference.selected_chain,
                    "node {idx} virtual selected-parent chain diverged from node 0"
                );
            }
            reference
        };

        let $deliver = |node: &JiopadNode<_>, blocks: Vec<Block>| -> (usize, usize) {
            let mut pending: VecDeque<Block> = blocks.into();
            let mut accepted = 0_usize;
            let mut retries = 0_usize;

            while !pending.is_empty() {
                let round_len = pending.len();
                let mut progressed = false;

                for _ in 0..round_len {
                    let block = pending.pop_front().expect("non-empty round");
                    match node.consensus_manager.submit_block(&block) {
                        Ok(_) => {
                            accepted += 1;
                            progressed = true;
                        }
                        Err(err) => {
                            let msg = err.to_string();
                            if msg.contains("missing parent block") {
                                retries += 1;
                                pending.push_back(block);
                            } else if msg.contains("duplicate block") {
                                progressed = true;
                            } else {
                                panic!("unexpected block relay error: {err}");
                            }
                        }
                    }
                }

                assert!(
                    progressed,
                    "gossip stalled with {} undeliverable blocks waiting on missing parents",
                    pending.len()
                );
            }

            (accepted, retries)
        };

        let $genesis = $nodes[0].consensus_manager.params().genesis.hash;
    };
    ($nodes:ident, $genesis:ident, $mine:ident, $snapshot:ident, $assert_conv:ident) => {
        let $mine = |node: &JiopadNode<_>, addr: &str| -> (Hash, Block) {
            for _ in 0..100 {
                match node.mine_one_block(addr, 100_000) {
                    Ok(Some(hash)) => {
                        let block = node
                            .consensus_manager
                            .get_block(hash)
                            .expect("read mined block")
                            .expect("mined block must exist");
                        return (hash, block);
                    }
                    Ok(None) => {
                        panic!("failed to find easy simnet PoW nonce within 100_000 iterations")
                    }
                    Err(err) => {
                        let msg = err.to_string().to_ascii_lowercase();
                        if msg.contains("old")
                            || msg.contains("timestamp")
                            || msg.contains("median")
                        {
                            std::thread::sleep(Duration::from_millis(1));
                            continue;
                        }
                        panic!("unexpected mining error: {err}");
                    }
                }
            }
            panic!("exhausted PMT timestamp retries while mining block");
        };

        let $snapshot = |node: &JiopadNode<_>, genesis: Hash| -> NodeSnapshot {
            let engine = node.consensus_manager.engine();
            let vs = engine
                .get_virtual_state()
                .expect("read virtual state")
                .expect("virtual state must exist");
            let sink = vs.ghostdag_data.selected_parent;
            let mut tips = node.consensus_manager.get_tips().expect("read tips");
            tips.sort_unstable();

            let mut selected_chain = Vec::new();
            let mut visited = HashSet::new();
            let mut cur = sink;
            loop {
                assert!(
                    visited.insert(cur),
                    "cycle detected in virtual selected-parent chain at {cur}"
                );
                selected_chain.push(cur);
                if cur == genesis {
                    break;
                }
                let gd = engine
                    .ghostdag_data(&cur)
                    .expect("read ghostdag_data")
                    .unwrap_or_else(|| panic!("missing ghostdag_data for {cur}"));
                assert_ne!(
                    gd.selected_parent,
                    Hash::ZERO,
                    "selected-parent chain did not terminate at genesis {genesis}"
                );
                cur = gd.selected_parent;
            }

            NodeSnapshot {
                sink,
                utxo_commitment: vs.utxo_commitment,
                blue_score: vs.ghostdag_data.blue_score,
                blue_work: vs.ghostdag_data.blue_work,
                tips,
                selected_chain,
            }
        };

        let $assert_conv = |nodes: &[JiopadNode<_>], genesis: Hash| -> NodeSnapshot {
            assert!(!nodes.is_empty(), "need at least one node");
            let reference = $snapshot(&nodes[0], genesis);
            for (idx, node) in nodes.iter().enumerate().skip(1) {
                let snap = $snapshot(node, genesis);
                assert_eq!(
                    snap.sink, reference.sink,
                    "node {idx} sink diverged from node 0"
                );
                assert_eq!(
                    snap.utxo_commitment, reference.utxo_commitment,
                    "node {idx} utxo_commitment (LtHash) diverged from node 0"
                );
                assert_eq!(
                    snap.blue_score, reference.blue_score,
                    "node {idx} blue_score diverged from node 0"
                );
                assert_eq!(
                    snap.blue_work, reference.blue_work,
                    "node {idx} blue_work diverged from node 0"
                );
                assert_eq!(
                    snap.tips, reference.tips,
                    "node {idx} DAG tip set diverged from node 0"
                );
                assert_eq!(
                    snap.selected_chain, reference.selected_chain,
                    "node {idx} virtual selected-parent chain diverged from node 0"
                );
            }
            reference
        };

        let $genesis = $nodes[0].consensus_manager.params().genesis.hash;
    };
}

macro_rules! boot_simnet_nodes {
    ($count:expr) => {
        (0..$count)
            .map(|_| {
                JiopadNode::new_in_memory(NodeConfig {
                    network: NetworkId::new(NetworkType::Simnet),
                    ..NodeConfig::default()
                })
                .expect("boot in-memory simnet node")
            })
            .collect::<Vec<_>>()
    };
}

#[test]
fn three_node_converges_under_reordered_delivery_and_partition_heal() {
    let nodes = boot_simnet_nodes!(3);
    with_sim_helpers!(
        nodes,
        genesis,
        mine_one,
        snapshot_node,
        assert_nodes_converged,
        deliver
    );
    let addrs: Vec<String> = (0..3).map(miner_addr).collect();

    // Partition phase: each node mines its own isolated branch.
    // Branch lengths differ (3, 3, 4) so competing tips exercise GHOSTDAG reorgs.
    let branch_lens = [3_usize, 3, 4];
    let mut all_blocks: Vec<Block> = Vec::new();
    for (node_idx, &count) in branch_lens.iter().enumerate() {
        for _ in 0..count {
            let (_hash, block) = mine_one(&nodes[node_idx], &addrs[node_idx]);
            all_blocks.push(block);
        }
    }

    // Confirm nodes are genuinely diverged before partition heals.
    assert_ne!(
        snapshot_node(&nodes[0], genesis).sink,
        snapshot_node(&nodes[1], genesis).sink
    );
    assert_ne!(
        snapshot_node(&nodes[1], genesis).sink,
        snapshot_node(&nodes[2], genesis).sink
    );

    // Partition heal: deliver all blocks in distinct out-of-order schedules.
    let mut order0 = all_blocks.clone();
    order0.reverse(); // strictly child-before-parent

    let mut order1 = all_blocks.clone();
    let mut rng1 = SimRng::new(0x51a0_0001);
    rng1.shuffle(&mut order1);

    let mut order2 = all_blocks.clone();
    let mut rng2 = SimRng::new(0x51a0_0002);
    rng2.shuffle(&mut order2);

    let (_, retries0) = deliver(&nodes[0], order0);
    let (_, retries1) = deliver(&nodes[1], order1);
    let (_, retries2) = deliver(&nodes[2], order2);

    assert!(
        retries0 > 0,
        "reversed delivery must exercise MissingParent orphan retries"
    );
    eprintln!("[SIM-001 partition_heal] retries per node = [{retries0}, {retries1}, {retries2}]");

    let healed = assert_nodes_converged(&nodes, genesis);
    assert_eq!(
        healed.tips.len(),
        3,
        "all three branch tips should be visible"
    );

    // Mine a merging block on node 0 referencing the converged tips and propagate.
    let (_merge_hash, merge_block) = mine_one(&nodes[0], &addrs[0]);
    for peer in nodes.iter().skip(1) {
        deliver(peer, vec![merge_block.clone()]);
    }
    let post_merge = assert_nodes_converged(&nodes, genesis);
    assert_eq!(post_merge.tips.len(), 1);
}

#[test]
fn four_node_high_bps_burst_convergence_and_metrics() {
    const NODE_COUNT: usize = 4;
    const TOTAL_BLOCKS: usize = 48;

    let nodes = boot_simnet_nodes!(NODE_COUNT);
    with_sim_helpers!(
        nodes,
        genesis,
        mine_one,
        _snapshot_node,
        assert_nodes_converged
    );
    let addrs: Vec<String> = (0..NODE_COUNT).map(miner_addr).collect();

    let mut rng = SimRng::new(0x4b95_b057);
    let mut in_flight: Vec<(usize, usize, Hash, Block)> = Vec::new();
    let mut pending_per_node: Vec<VecDeque<(Hash, Block)>> =
        (0..NODE_COUNT).map(|_| VecDeque::new()).collect();
    let mut mined_at: HashMap<Hash, Instant> = HashMap::with_capacity(TOTAL_BLOCKS);
    let mut accepted_by: HashMap<Hash, HashSet<usize>> = HashMap::with_capacity(TOTAL_BLOCKS);
    let mut remote_accept_latencies_ms: Vec<f64> = Vec::new();
    let mut convergence_latencies_ms: Vec<f64> = Vec::new();
    let mut missing_parent_retries = 0_usize;

    let flush_due = |step: usize,
                     flush_all: bool,
                     in_flight: &mut Vec<(usize, usize, Hash, Block)>,
                     pending_per_node: &mut [VecDeque<(Hash, Block)>],
                     mined_at: &HashMap<Hash, Instant>,
                     accepted_by: &mut HashMap<Hash, HashSet<usize>>,
                     remote_accept_latencies_ms: &mut Vec<f64>,
                     convergence_latencies_ms: &mut Vec<f64>,
                     missing_parent_retries: &mut usize| {
        let mut remaining = Vec::with_capacity(in_flight.len());
        for item in in_flight.drain(..) {
            if flush_all || item.0 <= step {
                pending_per_node[item.1].push_back((item.2, item.3));
            } else {
                remaining.push(item);
            }
        }
        *in_flight = remaining;

        loop {
            let mut progressed = false;
            for (dst, queue) in pending_per_node.iter_mut().enumerate() {
                let round_len = queue.len();
                for _ in 0..round_len {
                    let (hash, block) = queue.pop_front().expect("non-empty queue");
                    match nodes[dst].consensus_manager.submit_block(&block) {
                        Ok(_) => {
                            let elapsed_ms = mined_at[&hash].elapsed().as_secs_f64() * 1_000.0;
                            remote_accept_latencies_ms.push(elapsed_ms);
                            let seen = accepted_by.entry(hash).or_default();
                            if seen.insert(dst) && seen.len() == NODE_COUNT {
                                convergence_latencies_ms.push(elapsed_ms);
                            }
                            progressed = true;
                        }
                        Err(err) => {
                            let msg = err.to_string();
                            if msg.contains("missing parent block") {
                                *missing_parent_retries += 1;
                                queue.push_back((hash, block));
                            } else if msg.contains("duplicate block") {
                                progressed = true;
                            } else {
                                panic!("node {dst} rejected honest block {hash}: {err}");
                            }
                        }
                    }
                }
            }
            if !progressed {
                break;
            }
        }
    };

    let burst_start = Instant::now();
    for step in 0..TOTAL_BLOCKS {
        // Pseudo-random miner selection with full coverage across all 4 nodes.
        let miner = if step < NODE_COUNT {
            step
        } else {
            (rng.next_u64() as usize) % NODE_COUNT
        };
        let (hash, block) = mine_one(&nodes[miner], &addrs[miner]);
        mined_at.insert(hash, Instant::now());
        accepted_by.entry(hash).or_default().insert(miner);

        // Schedule out-of-order per-link delivery with deterministic 0..=4 step jitter.
        let mut peers: Vec<usize> = (0..NODE_COUNT).filter(|&p| p != miner).collect();
        rng.shuffle(&mut peers);
        for dst in peers {
            let jitter = (rng.next_u64() as usize) % 5;
            in_flight.push((step + jitter, dst, hash, block.clone()));
        }

        flush_due(
            step,
            false,
            &mut in_flight,
            &mut pending_per_node,
            &mined_at,
            &mut accepted_by,
            &mut remote_accept_latencies_ms,
            &mut convergence_latencies_ms,
            &mut missing_parent_retries,
        );
    }

    // Drain all remaining delayed packets and out-of-order pending blocks.
    flush_due(
        usize::MAX,
        true,
        &mut in_flight,
        &mut pending_per_node,
        &mined_at,
        &mut accepted_by,
        &mut remote_accept_latencies_ms,
        &mut convergence_latencies_ms,
        &mut missing_parent_retries,
    );
    let total_elapsed = burst_start.elapsed();

    for (dst, q) in pending_per_node.iter().enumerate() {
        assert!(
            q.is_empty(),
            "node {dst} still has {} undelivered blocks after flush",
            q.len()
        );
    }

    let snap = assert_nodes_converged(&nodes, genesis);
    assert_eq!(
        convergence_latencies_ms.len(),
        TOTAL_BLOCKS,
        "every mined block must reach all {NODE_COUNT} nodes"
    );

    remote_accept_latencies_ms.sort_by(f64::total_cmp);
    convergence_latencies_ms.sort_by(f64::total_cmp);
    let bps = TOTAL_BLOCKS as f64 / total_elapsed.as_secs_f64();

    eprintln!(
        "[SIM-001 4-node burst] blocks={TOTAL_BLOCKS}, elapsed_ms={:.2}, bps={bps:.2}, \
         missing_parent_retries={missing_parent_retries}",
        total_elapsed.as_secs_f64() * 1_000.0
    );
    eprintln!(
        "[SIM-001 4-node latency] remote_accept p50={:.2}ms p95={:.2}ms max={:.2}ms | \
         full_convergence p50={:.2}ms p95={:.2}ms max={:.2}ms",
        percentile_ms(&remote_accept_latencies_ms, 0.50),
        percentile_ms(&remote_accept_latencies_ms, 0.95),
        remote_accept_latencies_ms.last().copied().unwrap_or(0.0),
        percentile_ms(&convergence_latencies_ms, 0.50),
        percentile_ms(&convergence_latencies_ms, 0.95),
        convergence_latencies_ms.last().copied().unwrap_or(0.0),
    );
    eprintln!(
        "[SIM-001 4-node state] sink={}, blue_score={}, tips={}, chain_len={}, utxo_commitment={}",
        snap.sink,
        snap.blue_score,
        snap.tips.len(),
        snap.selected_chain.len(),
        snap.utxo_commitment,
    );
}

#[test]
fn invalid_pow_block_does_not_poison_honest_convergence() {
    let nodes = boot_simnet_nodes!(3);
    with_sim_helpers!(
        nodes,
        genesis,
        mine_one,
        _snapshot_node,
        assert_nodes_converged,
        deliver
    );
    let addrs: Vec<String> = (0..3).map(miner_addr).collect();

    // Mine a valid anchor block on node 0.
    let (valid_hash, valid_block) = mine_one(&nodes[0], &addrs[0]);

    // Craft a block derived from `valid_block` with a guaranteed invalid PoW nonce.
    let mut invalid_block = valid_block.clone();
    let mut found_invalid = false;
    for _ in 0..128 {
        invalid_block.header.nonce = invalid_block.header.nonce.wrapping_add(1);
        invalid_block.header.finalize();
        if invalid_block.header.hash == valid_hash {
            continue;
        }
        if let Err(err) = nodes[1]
            .consensus_manager
            .engine()
            .validate_header(&invalid_block.header)
            && err.to_string().contains("proof-of-work")
        {
            found_invalid = true;
            break;
        }
    }
    assert!(found_invalid, "expected to find an invalid-PoW nonce");

    // Inject invalid-PoW block into node 1 and verify strict rejection with zero state pollution.
    let inject_err = nodes[1]
        .consensus_manager
        .submit_block(&invalid_block)
        .expect_err("invalid-PoW block must be rejected");
    assert!(
        inject_err.to_string().contains("proof-of-work"),
        "expected InvalidPow rejection, got: {inject_err}"
    );
    assert!(
        !nodes[1]
            .consensus_manager
            .has_block(&invalid_block.header.hash)
            .expect("has_block"),
        "rejected invalid-PoW block must not be stored"
    );

    // Propagate the legitimate block and mine competing follow-up blocks across all 3 nodes.
    deliver(&nodes[1], vec![valid_block.clone()]);
    deliver(&nodes[2], vec![valid_block]);

    let mut followups = Vec::new();
    for (idx, node) in nodes.iter().enumerate() {
        for _ in 0..2 {
            let (_h, blk) = mine_one(node, &addrs[idx]);
            followups.push(blk);
        }
    }
    followups.reverse();

    for node in &nodes {
        deliver(node, followups.clone());
    }

    let snap = assert_nodes_converged(&nodes, genesis);
    assert!(
        !nodes[1]
            .consensus_manager
            .has_block(&invalid_block.header.hash)
            .expect("has_block post-convergence"),
        "invalid-PoW hash must remain absent after convergence"
    );
    assert_eq!(snap.tips.len(), 3);
}
