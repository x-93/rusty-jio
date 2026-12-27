use std::hint::black_box;
use std::sync::Arc;

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use jio_consensus::consensus::ConsensusEngine;
use jio_consensus::model::services::reachability::DbReachabilityService;
use jio_consensus::model::stores::ghostdag::{DbGhostdagStore, GhostdagData};
use jio_consensus::model::stores::headers::DbHeadersStore;
use jio_consensus::model::stores::reachability::DbReachabilityStore;
use jio_consensus::model::stores::relations::DbRelationsStore;
use jio_consensus::processes::difficulty::calc_work;
use jio_consensus::processes::ghostdag::protocol::GhostdagManager;
use jio_consensus::processes::reachability::inquirer::ReachabilityInquirer;
use jio_consensus::processes::reachability::tree::ReachabilityTree;
use jio_consensus::processes::window::compute_window_state;
use jio_consensus_core::block::Block;
use jio_consensus_core::config::bps::Bps;
use jio_consensus_core::config::params::{MAINNET_PARAMS, Params};
use jio_consensus_core::constants::{BLOCK_VERSION, TX_VERSION};
use jio_consensus_core::hashing;
use jio_consensus_core::header::Header;
use jio_consensus_core::merkle::calc_merkle_root;
use jio_consensus_core::subnets::SubnetworkId;
use jio_consensus_core::tx::script_public_key::ScriptPublicKey;
use jio_consensus_core::tx::{Transaction, TransactionOutput};
use jio_database::cache::CachePolicy;
use jio_database::db::MemoryStore;
use jio_hashes::Hash;
use jio_pow::{EpochScratchpad, State as PowState};

const EASY_BITS: u32 = 0x207f_ffff;
const BASE_TS: u64 = 1_700_000_000_000;

struct SyntheticDag {
    genesis: Hash,
    headers: Arc<DbHeadersStore<MemoryStore>>,
    relations: Arc<DbRelationsStore<MemoryStore>>,
    reachability: Arc<DbReachabilityStore<MemoryStore>>,
    ghostdag: Arc<DbGhostdagStore<MemoryStore>>,
    tips: Vec<Hash>,
    chain_pair: (Hash, Hash),
    non_chain_pair: (Hash, Hash),
}

fn build_parallel_dag(rounds: usize, width: usize, k: u16) -> SyntheticDag {
    let db = Arc::new(MemoryStore::new());
    let policy = CachePolicy { max_items: 8_192 };
    let headers = Arc::new(DbHeadersStore::new(Arc::clone(&db), policy));
    let relations = Arc::new(DbRelationsStore::new(Arc::clone(&db), policy));
    let reachability = Arc::new(DbReachabilityStore::new(Arc::clone(&db), policy));
    let ghostdag = Arc::new(DbGhostdagStore::new(Arc::clone(&db), policy));

    let genesis = Hash::from_u64_word(1);
    let genesis_hdr = Header::new_finalized(
        BLOCK_VERSION,
        vec![vec![]],
        Hash::ZERO,
        Hash::ZERO,
        Hash::ZERO,
        BASE_TS,
        EASY_BITS,
        0,
        0,
        0.into(),
        0,
        genesis,
    );
    headers.insert(&genesis_hdr).expect("insert genesis header");
    relations.insert(genesis, &[]).expect("insert genesis rel");
    ReachabilityTree::new(&reachability)
        .init_origin(genesis)
        .expect("init origin");
    ghostdag
        .insert(genesis, &GhostdagData::default())
        .expect("insert genesis gd");

    let gd_manager = GhostdagManager::new(
        genesis,
        k,
        Arc::clone(&ghostdag),
        Arc::clone(&relations),
        Arc::clone(&headers),
        DbReachabilityService::new(Arc::clone(&reachability)),
    );
    let tree = ReachabilityTree::new(&reachability);

    let mut prev_round = vec![genesis];
    let mut next_id = 2_u64;
    let mut early_branch_a = genesis;
    let mut early_branch_b = genesis;
    let mut chain_descendant = genesis;

    for r in 1..=rounds {
        let mut cur_round = Vec::with_capacity(width);
        let parents = prev_round.clone();
        for w in 0..width {
            let h = Hash::from_u64_word(next_id);
            next_id += 1;
            let gd = gd_manager.ghostdag(&parents, None).expect("gd");
            let sp = gd.selected_parent;
            let sp_daa = headers
                .get_compact(sp)
                .expect("sp compact")
                .expect("present")
                .daa_score;
            let mut hdr = Header::new_finalized(
                BLOCK_VERSION,
                vec![parents.clone()],
                Hash::ZERO,
                Hash::ZERO,
                Hash::ZERO,
                BASE_TS + (r as u64) * 31 + (w as u64),
                EASY_BITS,
                next_id,
                sp_daa + gd.mergeset_size() as u64,
                gd.blue_work,
                gd.blue_score,
                genesis,
            );
            // Use deterministic synthetic hash for fast DAG construction (no PoW).
            hdr.hash = h;
            headers.insert(&hdr).expect("insert header");
            relations.insert(h, &parents).expect("insert rel");
            tree.add_dag_block(h, sp, &parents).expect("add reach");
            ghostdag.insert(h, &gd).expect("insert gd");
            cur_round.push(h);

            if r == 2 && w == 0 {
                early_branch_a = h;
            }
            if r == 2 && w == 1 {
                early_branch_b = h;
            }
            if r == rounds && w == 0 {
                chain_descendant = h;
            }
        }
        prev_round = cur_round;
    }

    SyntheticDag {
        genesis,
        headers,
        relations,
        reachability,
        ghostdag,
        tips: prev_round,
        chain_pair: (genesis, chain_descendant),
        non_chain_pair: (early_branch_a, early_branch_b),
    }
}

fn bench_dag_hot_paths(c: &mut Criterion) {
    // 1. GHOSTDAG coloring + mergeset ordering under 16-BPS and 32-BPS parameters.
    let dag_16 = build_parallel_dag(20, 16, Bps::<16>::ghostdag_k());
    let gd_16 = GhostdagManager::new(
        dag_16.genesis,
        Bps::<16>::ghostdag_k(),
        Arc::clone(&dag_16.ghostdag),
        Arc::clone(&dag_16.relations),
        Arc::clone(&dag_16.headers),
        DbReachabilityService::new(Arc::clone(&dag_16.reachability)),
    );
    let mut gd_group = c.benchmark_group("dag_ghostdag");
    gd_group.throughput(Throughput::Elements(1));
    gd_group.bench_function("k190_16bps_16tips", |b| {
        b.iter(|| {
            gd_16
                .ghostdag(black_box(&dag_16.tips), Some(Bps::<16>::mergeset_size_limit()))
                .expect("ghostdag 16bps")
        })
    });

    let dag_32 = build_parallel_dag(20, 16, Bps::<32>::ghostdag_k());
    let gd_32 = GhostdagManager::new(
        dag_32.genesis,
        Bps::<32>::ghostdag_k(),
        Arc::clone(&dag_32.ghostdag),
        Arc::clone(&dag_32.relations),
        Arc::clone(&dag_32.headers),
        DbReachabilityService::new(Arc::clone(&dag_32.reachability)),
    );
    gd_group.bench_function("k362_32bps_16tips", |b| {
        b.iter(|| {
            gd_32
                .ghostdag(black_box(&dag_32.tips), Some(Bps::<32>::mergeset_size_limit()))
                .expect("ghostdag 32bps")
        })
    });
    gd_group.finish();

    // 2. Reachability ancestor queries (chain hit vs non-chain FCS BFS).
    let inq = ReachabilityInquirer::new(&dag_16.reachability);
    let mut reach_group = c.benchmark_group("dag_reachability");
    reach_group.bench_function("is_dag_ancestor_chain_hit", |b| {
        b.iter(|| {
            inq.is_dag_ancestor_of(black_box(dag_16.chain_pair.0), black_box(dag_16.chain_pair.1))
                .expect("chain query")
        })
    });
    reach_group.bench_function("is_dag_ancestor_non_chain_fcs", |b| {
        b.iter(|| {
            inq.is_dag_ancestor_of(
                black_box(dag_16.non_chain_pair.0),
                black_box(dag_16.non_chain_pair.1),
            )
            .expect("non-chain query")
        })
    });
    reach_group.finish();

    // 3. Window state (DAA + PMT collection using get_header).
    let params: Params = MAINNET_PARAMS;
    let tip = dag_16.tips[0];
    let tip_daa = dag_16
        .headers
        .get_compact(tip)
        .expect("compact")
        .expect("present")
        .daa_score;
    c.bench_function("dag_window/compute_window_state", |b| {
        b.iter(|| {
            compute_window_state(
                &dag_16.headers,
                &dag_16.ghostdag,
                &params,
                black_box(tip),
                tip_daa,
                EASY_BITS,
            )
            .expect("window state")
        })
    });

    // 4. End-to-end submit_block overhead (pre-mined valid coinbase child on fresh engine).
    let mut submit_params = MAINNET_PARAMS;
    submit_params.genesis.bits = EASY_BITS;
    submit_params.genesis.daa_score = 0;
    submit_params.genesis.hash = Header::from(&submit_params.genesis).hash;
    let genesis_hash = submit_params.genesis.hash;
    let genesis_ts = submit_params.genesis.timestamp;

    let setup_engine =
        ConsensusEngine::new(submit_params.clone(), MemoryStore::new()).expect("setup engine");
    let scratchpad: Arc<EpochScratchpad> = setup_engine
        .epoch_scratchpad(setup_engine.epoch_seed())
        .expect("scratchpad");
    let genesis_commit = setup_engine
        .utxo_commitment(&genesis_hash)
        .expect("commit lookup")
        .expect("commit present");
    let subsidy = setup_engine.calc_block_subsidy(1);
    let mut cb_payload = Vec::with_capacity(21);
    cb_payload.extend_from_slice(&1_u64.to_le_bytes());
    cb_payload.extend_from_slice(&subsidy.to_le_bytes());
    cb_payload.extend_from_slice(&0_u16.to_le_bytes());
    cb_payload.push(0);
    let cb_tx = Transaction::new(
        TX_VERSION,
        Vec::new(),
        vec![TransactionOutput::new(
            subsidy,
            ScriptPublicKey::new(0, vec![0xaa; 34]),
        )],
        0,
        SubnetworkId::COINBASE,
        0,
        cb_payload,
    );
    let mut hdr = Header::new_finalized(
        BLOCK_VERSION,
        vec![vec![genesis_hash]],
        calc_merkle_root(&[hashing::tx::hash(&cb_tx)]),
        calc_merkle_root(&[cb_tx.id()]),
        genesis_commit,
        genesis_ts + 1_000,
        EASY_BITS,
        0,
        1,
        calc_work(EASY_BITS),
        1,
        genesis_hash,
    );
    let pow = PowState::with_epoch(&hdr, scratchpad).expect("pow");
    hdr.nonce = (0_u64..10_000)
        .find(|&n| pow.check_pow(n).0)
        .expect("nonce");
    hdr.finalize();
    let block = Block::new(hdr, vec![cb_tx]);

    let mut submit_group = c.benchmark_group("consensus_submit");
    submit_group.throughput(Throughput::Elements(1));
    submit_group.bench_function("submit_block_genesis_child", |b| {
        b.iter_batched(
            || ConsensusEngine::new(submit_params.clone(), MemoryStore::new()).expect("engine"),
            |engine| engine.submit_block(black_box(&block)).expect("accepted"),
            criterion::BatchSize::SmallInput,
        )
    });
    submit_group.finish();
}

criterion_group!(benches, bench_dag_hot_paths);
criterion_main!(benches);
