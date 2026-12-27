pub mod ibd;

use std::collections::{HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use jio_consensus::errors::ConsensusError;
use jio_consensus::pipeline::header_processor::post_pow_validation::validate_header_pow;
use jio_consensus_core::block::Block;
use jio_consensus_core::errors::consensus::ConsensusCoreError;
use jio_consensus_core::tx::Transaction;
use jio_core::time::unix_now as unix_now_ms;
use jio_database::KeyValueStore;
use jio_hashes::Hash;
use jio_p2p::common::{
    MAX_ADDRESSES_PER_MSG, MAX_BLOCK_LOCATOR_HASHES, MAX_HEADERS_PER_MSG, MAX_INV_TX_IDS,
    MAX_REQUEST_TX_IDS, NetAddress, P2pError,
};
use jio_p2p::core::P2pMessage;
use jio_p2p::core::compact::{
    CompactBlock, CompactBlockTxns, CompactReconstruction, RequestCompactBlockTxns,
    reconstruct_compact_block, reconstruct_compact_block_with_txns,
};
use jio_p2p::core::peer::{
    PENALTY_INVALID_HEADER, PENALTY_INVALID_POW, PENALTY_INVALID_QUHASH, PENALTY_INVALID_TX,
    PENALTY_MESSAGE_BOUNDS, PENALTY_NONE,
};

/// Maximum number of in-flight compact blocks awaiting missing-tx delta replies per peer router.
const MAX_PENDING_COMPACT_BLOCKS: usize = 32;
/// Maximum number of in-flight block requests tracked per peer router for deduplication.
const MAX_IN_FLIGHT_BLOCKS: usize = 1_024;
/// Maximum number of in-flight transaction requests tracked per peer router for deduplication.
const MAX_IN_FLIGHT_TXS: usize = 10_000;

/// Bounded FIFO deduplication set for in-flight block and transaction pulls.
struct InFlightSet {
    max_entries: usize,
    set: HashSet<Hash>,
    order: VecDeque<Hash>,
}

impl InFlightSet {
    fn new(max_entries: usize) -> Self {
        Self {
            max_entries: max_entries.max(1),
            set: HashSet::new(),
            order: VecDeque::new(),
        }
    }

    /// Inserts `hash`, returning `true` if newly added or `false` if already in flight.
    fn insert(&mut self, hash: Hash) -> bool {
        if self.set.contains(&hash) {
            return false;
        }
        while self.set.len() >= self.max_entries {
            if let Some(evicted) = self.order.pop_front() {
                self.set.remove(&evicted);
            } else {
                break;
            }
        }
        self.set.insert(hash);
        self.order.push_back(hash);
        true
    }

    fn remove(&mut self, hash: &Hash) {
        if self.set.remove(hash) {
            self.order.retain(|h| h != hash);
        }
    }
}

use crate::flow_context::FlowContext;
use crate::flow_trait::Flow;

/// Maps a [`ConsensusError`] to a deterministic `(penalty_points, reason)` pair.
pub fn consensus_error_penalty(err: &ConsensusError) -> (u32, &'static str) {
    match err {
        ConsensusError::MissingParent(_) => (PENALTY_NONE, ""),
        ConsensusError::DuplicateBlock(_) => (PENALTY_NONE, ""),
        ConsensusError::InvalidPow => (PENALTY_INVALID_POW, "invalid proof-of-work"),
        ConsensusError::TxValidation(_) => (PENALTY_INVALID_TX, "transaction validation failed"),
        ConsensusError::QuHash(_) => (PENALTY_INVALID_QUHASH, "invalid QuHash commitment"),
        ConsensusError::Core(core_err) => match core_err {
            ConsensusCoreError::MissingParent(_) | ConsensusCoreError::DuplicateBlock(_) => {
                (PENALTY_NONE, "")
            }
            ConsensusCoreError::InvalidPow => (PENALTY_INVALID_POW, "invalid proof-of-work"),
            ConsensusCoreError::InvalidHeaderHash
            | ConsensusCoreError::UnsupportedVersion(_)
            | ConsensusCoreError::MissingParents
            | ConsensusCoreError::ZeroTimestamp
            | ConsensusCoreError::TimeTooOld { .. }
            | ConsensusCoreError::Block(_)
            | ConsensusCoreError::Coinbase(_)
            | ConsensusCoreError::Difficulty(_)
            | ConsensusCoreError::Pruning(_) => {
                (PENALTY_INVALID_HEADER, "invalid header or block rule")
            }
            ConsensusCoreError::Tx(_)
            | ConsensusCoreError::TxValidation(_)
            | ConsensusCoreError::Utxo(_) => {
                (PENALTY_INVALID_TX, "invalid transaction or UTXO rule")
            }
            ConsensusCoreError::QuHash(_) => {
                (PENALTY_INVALID_QUHASH, "invalid QuHash commitment")
            }
            ConsensusCoreError::Config(_)
            | ConsensusCoreError::Sync(_)
            | ConsensusCoreError::Traversal(_)
            | ConsensusCoreError::Database(_)
            | ConsensusCoreError::Pow(_)
            | ConsensusCoreError::Virtual(_) => (PENALTY_NONE, ""),
        },
        ConsensusError::Database(_) | ConsensusError::Pow(_) | ConsensusError::Virtual(_) => {
            (PENALTY_NONE, "")
        }
    }
}

/// Classifies mempool insertion errors into peer penalty points without penalizing
/// benign duplicates, fee-policy rejections, or local capacity pressure.
fn mempool_error_penalty(err_msg: &str) -> (u32, &'static str) {
    if err_msg.contains("coinbase")
        || err_msg.contains("exceeds maximum")
        || err_msg.contains("double-spend")
        || err_msg.contains("transaction error")
    {
        (PENALTY_INVALID_TX, "invalid mempool transaction")
    } else {
        (PENALTY_NONE, "")
    }
}

struct PendingCompactBlock {
    compact: CompactBlock,
    missing_indexes: Vec<u16>,
}

#[derive(Default)]
struct PendingCompactStore {
    entries: HashMap<Hash, PendingCompactBlock>,
    order: VecDeque<Hash>,
}

impl PendingCompactStore {
    fn insert(&mut self, hash: Hash, pending: PendingCompactBlock) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.entries.entry(hash) {
            e.insert(pending);
            return;
        }
        while self.entries.len() >= MAX_PENDING_COMPACT_BLOCKS {
            if let Some(evicted) = self.order.pop_front() {
                self.entries.remove(&evicted);
            } else {
                break;
            }
        }
        self.entries.insert(hash, pending);
        self.order.push_back(hash);
    }

    fn remove(&mut self, hash: &Hash) -> Option<PendingCompactBlock> {
        let removed = self.entries.remove(hash)?;
        self.order.retain(|h| h != hash);
        Some(removed)
    }
}

/// v5 protocol flow processor handling ping, address exchange, block/compact-block relay, headers, tx relay, orphan resolution, and IBD.
pub struct V5FlowRouter<S: KeyValueStore> {
    ctx: Arc<FlowContext<S>>,
    peer_addr: SocketAddr,
    pending_compact: Mutex<PendingCompactStore>,
    in_flight_blocks: Mutex<InFlightSet>,
    in_flight_txs: Mutex<InFlightSet>,
}

impl<S: KeyValueStore> V5FlowRouter<S> {
    pub fn new(ctx: Arc<FlowContext<S>>, peer_addr: SocketAddr) -> Self {
        Self {
            ctx,
            peer_addr,
            pending_compact: Mutex::new(PendingCompactStore::default()),
            in_flight_blocks: Mutex::new(InFlightSet::new(MAX_IN_FLIGHT_BLOCKS)),
            in_flight_txs: Mutex::new(InFlightSet::new(MAX_IN_FLIGHT_TXS)),
        }
    }

    fn mempool_snapshot(&self) -> Result<Vec<(Hash, Transaction)>, P2pError> {
        let pool = self
            .ctx
            .mempool
            .read()
            .map_err(|_| P2pError::LockPoisoned)?;
        Ok(pool
            .prioritized_entries()
            .into_iter()
            .map(|(id, entry)| (id, entry.tx.clone()))
            .collect())
    }

    fn handle_block(&self, block: Block) -> Result<Vec<P2pMessage>, P2pError> {
        let mut queue = VecDeque::from([block]);
        let mut requests = Vec::new();
        while let Some(blk) = queue.pop_front() {
            let hash = blk.hash();
            match self.ctx.consensus_manager.submit_block(&blk) {
                Ok(_) => {
                    self.ctx
                        .hub
                        .broadcast(&P2pMessage::InvRelayBlock { hash }, Some(self.peer_addr));
                    if let Ok(mut orphans) = self.ctx.orphans.write() {
                        for child in orphans.take_children(&hash) {
                            queue.push_back(child);
                        }
                    }
                }
                Err(ConsensusError::MissingParent(parent)) => {
                    // Verify header PoW before inserting into orphans or requesting `parent`
                    // so zero-PoW blocks cannot flood the orphan pool (SEC-004 P2 #1).
                    let engine = self.ctx.consensus_manager.engine();
                    let pow_res = match engine.epoch_scratchpad(engine.epoch_seed()) {
                        Ok(scratchpad) => validate_header_pow(&blk.header, scratchpad),
                        Err(_) => continue,
                    };
                    if let Err(err) = pow_res {
                        let (points, reason) = consensus_error_penalty(&err);
                        if points > 0 {
                            let outcome = self.ctx.penalize_peer(self.peer_addr, points, reason);
                            if outcome.should_ban {
                                return Err(P2pError::PeerMisbehaving {
                                    addr: self.peer_addr,
                                    score: outcome.total_score,
                                });
                            }
                        }
                        continue;
                    }
                    if let Ok(mut orphans) = self.ctx.orphans.write() {
                        orphans.insert_from_peer(self.peer_addr, blk);
                    }
                    requests.push(P2pMessage::RequestBlock { hash: parent });
                }
                Err(ConsensusError::DuplicateBlock(_)) => {}
                Err(err) => {
                    let (points, reason) = consensus_error_penalty(&err);
                    if points > 0 {
                        let outcome = self.ctx.penalize_peer(self.peer_addr, points, reason);
                        if outcome.should_ban {
                            return Err(P2pError::PeerMisbehaving {
                                addr: self.peer_addr,
                                score: outcome.total_score,
                            });
                        }
                    }
                }
            }
        }
        Ok(requests)
    }
}

impl<S: KeyValueStore> Flow for V5FlowRouter<S> {
    fn name(&self) -> &'static str {
        "v5-flow-router"
    }

    fn handle_message(&self, msg: P2pMessage) -> Result<Vec<P2pMessage>, P2pError> {
        match msg {
            P2pMessage::Ping { nonce } => Ok(vec![P2pMessage::Pong { nonce }]),
            P2pMessage::Pong { .. } => Ok(Vec::new()),
            P2pMessage::RequestAddresses => {
                let now = unix_now_ms();
                let addrs = self
                    .ctx
                    .address_manager
                    .get_addresses(64)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|a| NetAddress::from_socket_addr(a, now))
                    .collect();
                Ok(vec![P2pMessage::Addresses(addrs)])
            }
            P2pMessage::Addresses(addrs) => {
                if addrs.len() > MAX_ADDRESSES_PER_MSG {
                    self.ctx.penalize_peer(
                        self.peer_addr,
                        PENALTY_MESSAGE_BOUNDS,
                        "addresses message exceeded limit",
                    );
                    return Err(P2pError::MessageBoundExceeded {
                        field: "addresses",
                        len: addrs.len(),
                        max: MAX_ADDRESSES_PER_MSG,
                    });
                }
                let sock_addrs: Vec<SocketAddr> =
                    addrs.into_iter().map(|a| a.to_socket_addr()).collect();
                let _ = self.ctx.address_manager.add_addresses(&sock_addrs);
                Ok(Vec::new())
            }
            P2pMessage::InvRelayBlock { hash } => {
                if self.ctx.consensus_manager.has_block(&hash).unwrap_or(false) {
                    Ok(Vec::new())
                } else {
                    let should_request = self
                        .in_flight_blocks
                        .lock()
                        .map(|mut set| set.insert(hash))
                        .unwrap_or(true);
                    if should_request {
                        Ok(vec![P2pMessage::RequestBlock { hash }])
                    } else {
                        Ok(Vec::new())
                    }
                }
            }
            P2pMessage::RequestBlock { hash } => {
                if let Ok(Some(block)) = self.ctx.consensus_manager.get_block(hash) {
                    Ok(vec![P2pMessage::Block(block)])
                } else {
                    Ok(Vec::new())
                }
            }
            P2pMessage::Block(block) => {
                if let Ok(mut set) = self.in_flight_blocks.lock() {
                    set.remove(&block.header.hash);
                }
                self.handle_block(block)
            }
            P2pMessage::CompactBlock(cb) => {
                let block_hash = cb.header.hash;
                // (1) Verify cached header hash integrity before touching in-flight state,
                // mempool, or pending cache (SEC-006 P2, SEC-009 P3 #3).
                if block_hash != jio_consensus_core::hashing::header::hash(&cb.header) {
                    let outcome = self.ctx.penalize_peer(
                        self.peer_addr,
                        PENALTY_INVALID_HEADER,
                        "compact block header hash mismatch",
                    );
                    if outcome.should_ban {
                        return Err(P2pError::PeerMisbehaving {
                            addr: self.peer_addr,
                            score: outcome.total_score,
                        });
                    }
                    return Ok(Vec::new());
                }
                if let Ok(mut set) = self.in_flight_blocks.lock() {
                    set.remove(&block_hash);
                }
                let engine = self.ctx.consensus_manager.engine();
                // (2) Skip already-known blocks with zero mempool snapshot or pending insert.
                if engine.has_block(&block_hash).unwrap_or(false) {
                    return Ok(Vec::new());
                }
                // (3) Verify header PoW before cloning mempool or inserting into pending cache (SEC-006 P2).
                let pow_res = match engine.epoch_scratchpad(engine.epoch_seed()) {
                    Ok(scratchpad) => validate_header_pow(&cb.header, scratchpad),
                    Err(_) => return Ok(Vec::new()),
                };
                if let Err(err) = pow_res {
                    let (points, reason) = consensus_error_penalty(&err);
                    if points > 0 {
                        let outcome = self.ctx.penalize_peer(self.peer_addr, points, reason);
                        if outcome.should_ban {
                            return Err(P2pError::PeerMisbehaving {
                                addr: self.peer_addr,
                                score: outcome.total_score,
                            });
                        }
                    }
                    return Ok(Vec::new());
                }
                // (4) Only now snapshot mempool and reconstruct or cache pending compact block.
                let mempool_txs = self.mempool_snapshot()?;
                match reconstruct_compact_block(&cb, mempool_txs) {
                    Ok(block) => self.handle_block(block),
                    Err(missing_indexes) if missing_indexes.is_empty() => {
                        let outcome = self.ctx.penalize_peer(
                            self.peer_addr,
                            PENALTY_INVALID_HEADER,
                            "malformed compact block structure",
                        );
                        if outcome.should_ban {
                            return Err(P2pError::PeerMisbehaving {
                                addr: self.peer_addr,
                                score: outcome.total_score,
                            });
                        }
                        Ok(Vec::new())
                    }
                    Err(missing_indexes) => {
                        if let Ok(mut pending) = self.pending_compact.lock() {
                            pending.insert(
                                block_hash,
                                PendingCompactBlock {
                                    compact: cb,
                                    missing_indexes: missing_indexes.clone(),
                                },
                            );
                        }
                        Ok(vec![P2pMessage::RequestCompactBlockTxns(
                            RequestCompactBlockTxns {
                                block_hash,
                                missing_indexes,
                            },
                        )])
                    }
                }
            }
            P2pMessage::RequestCompactBlockTxns(req) => {
                let Ok(Some(block)) = self.ctx.consensus_manager.get_block(req.block_hash) else {
                    return Ok(Vec::new());
                };
                let mut seen = HashSet::with_capacity(req.missing_indexes.len());
                let mut txs = Vec::with_capacity(req.missing_indexes.len());
                for idx in req.missing_indexes {
                    if !seen.insert(idx) {
                        continue;
                    }
                    let Some(tx) = block.transactions.get(usize::from(idx)) else {
                        let outcome = self.ctx.penalize_peer(
                            self.peer_addr,
                            PENALTY_INVALID_HEADER,
                            "compact block missing index out of bounds",
                        );
                        if outcome.should_ban {
                            return Err(P2pError::PeerMisbehaving {
                                addr: self.peer_addr,
                                score: outcome.total_score,
                            });
                        }
                        return Ok(Vec::new());
                    };
                    txs.push(tx.clone());
                }
                Ok(vec![P2pMessage::CompactBlockTxns(CompactBlockTxns {
                    block_hash: req.block_hash,
                    txs,
                })])
            }
            P2pMessage::CompactBlockTxns(resp) => {
                let pending = self
                    .pending_compact
                    .lock()
                    .ok()
                    .and_then(|mut store| store.remove(&resp.block_hash));
                let Some(pending) = pending else {
                    return Ok(Vec::new());
                };
                let mempool_txs = self.mempool_snapshot()?;
                match reconstruct_compact_block_with_txns(
                    &pending.compact,
                    mempool_txs,
                    &pending.missing_indexes,
                    &resp.txs,
                ) {
                    CompactReconstruction::Complete(block) => self.handle_block(*block),
                    CompactReconstruction::Missing(still_missing) => {
                        if let Ok(mut store) = self.pending_compact.lock() {
                            store.insert(
                                resp.block_hash,
                                PendingCompactBlock {
                                    compact: pending.compact,
                                    missing_indexes: still_missing.clone(),
                                },
                            );
                        }
                        Ok(vec![P2pMessage::RequestCompactBlockTxns(
                            RequestCompactBlockTxns {
                                block_hash: resp.block_hash,
                                missing_indexes: still_missing,
                            },
                        )])
                    }
                    CompactReconstruction::Invalid(reason) => {
                        let outcome = self.ctx.penalize_peer(
                            self.peer_addr,
                            PENALTY_INVALID_HEADER,
                            reason,
                        );
                        if outcome.should_ban {
                            return Err(P2pError::PeerMisbehaving {
                                addr: self.peer_addr,
                                score: outcome.total_score,
                            });
                        }
                        Ok(Vec::new())
                    }
                }
            }
            P2pMessage::InvTransactions { ids } => {
                if ids.len() > MAX_INV_TX_IDS {
                    self.ctx.penalize_peer(
                        self.peer_addr,
                        PENALTY_MESSAGE_BOUNDS,
                        "inv_transactions exceeded limit",
                    );
                    return Err(P2pError::MessageBoundExceeded {
                        field: "inv_transactions.ids",
                        len: ids.len(),
                        max: MAX_INV_TX_IDS,
                    });
                }
                let pool = self
                    .ctx
                    .mempool
                    .read()
                    .map_err(|_| P2pError::LockPoisoned)?;
                let mut missing = Vec::new();
                let mut in_flight = self
                    .in_flight_txs
                    .lock()
                    .map_err(|_| P2pError::LockPoisoned)?;
                for id in ids {
                    if pool.contains(&id) {
                        continue;
                    }
                    if in_flight.insert(id) {
                        missing.push(id);
                        if missing.len() >= MAX_REQUEST_TX_IDS {
                            break;
                        }
                    }
                }
                if missing.is_empty() {
                    Ok(Vec::new())
                } else {
                    Ok(vec![P2pMessage::RequestTransactions { ids: missing }])
                }
            }
            P2pMessage::RequestTransactions { ids } => {
                if ids.len() > MAX_REQUEST_TX_IDS {
                    self.ctx.penalize_peer(
                        self.peer_addr,
                        PENALTY_MESSAGE_BOUNDS,
                        "request_transactions exceeded limit",
                    );
                    return Err(P2pError::MessageBoundExceeded {
                        field: "request_transactions.ids",
                        len: ids.len(),
                        max: MAX_REQUEST_TX_IDS,
                    });
                }
                let pool = self
                    .ctx
                    .mempool
                    .read()
                    .map_err(|_| P2pError::LockPoisoned)?;
                let mut out = Vec::new();
                for id in ids {
                    if let Some(entry) = pool.get(&id) {
                        out.push(P2pMessage::Transaction(entry.tx.clone()));
                    }
                }
                Ok(out)
            }
            P2pMessage::Transaction(tx) => {
                let id = jio_consensus_core::hashing::tx::id(&tx);
                if let Ok(mut in_flight) = self.in_flight_txs.lock() {
                    in_flight.remove(&id);
                }
                // Validate against current UTXO set and virtual state before mempool
                // insertion or relay; use actual computed (mass, fee) (SEC-004 P1 #1).
                let (mass, fee) = match self
                    .ctx
                    .consensus_manager
                    .engine()
                    .validate_mempool_tx(&tx)
                {
                    Ok(mf) => mf,
                    Err(err) => {
                        let (points, reason) = consensus_error_penalty(&err);
                        if points > 0 {
                            let outcome = self.ctx.penalize_peer(self.peer_addr, points, reason);
                            if outcome.should_ban {
                                return Err(P2pError::PeerMisbehaving {
                                    addr: self.peer_addr,
                                    score: outcome.total_score,
                                });
                            }
                        }
                        return Ok(Vec::new());
                    }
                };
                let insert_res = {
                    let mut pool = self
                        .ctx
                        .mempool
                        .write()
                        .map_err(|_| P2pError::LockPoisoned)?;
                    pool.insert(tx, mass, fee)
                };
                match insert_res {
                    Ok(()) => {
                        self.ctx.hub.broadcast(
                            &P2pMessage::InvTransactions { ids: vec![id] },
                            Some(self.peer_addr),
                        );
                    }
                    Err(err) => {
                        let (points, reason) = mempool_error_penalty(&err.to_string());
                        if points > 0 {
                            let outcome = self.ctx.penalize_peer(self.peer_addr, points, reason);
                            if outcome.should_ban {
                                return Err(P2pError::PeerMisbehaving {
                                    addr: self.peer_addr,
                                    score: outcome.total_score,
                                });
                            }
                        }
                    }
                }
                Ok(Vec::new())
            }
            P2pMessage::RequestHeaders {
                low_hash,
                high_hash,
            } => {
                let engine = self.ctx.consensus_manager.engine();
                let start = if high_hash != Hash::ZERO {
                    high_hash
                } else {
                    engine
                        .get_tips()
                        .ok()
                        .and_then(|tips| tips.into_iter().next())
                        .unwrap_or(self.ctx.consensus_manager.params().genesis.hash)
                };
                let mut headers = Vec::new();
                let mut seen = HashSet::new();
                let mut cursor = start;
                while headers.len() < MAX_HEADERS_PER_MSG
                    && cursor != low_hash
                    && seen.insert(cursor)
                {
                    let Ok(Some(header)) = engine.get_header(cursor) else {
                        break;
                    };
                    let next = header.direct_parents().first().copied();
                    headers.push(header);
                    match next {
                        Some(parent) if parent != Hash::ZERO => cursor = parent,
                        _ => break,
                    }
                }
                headers.reverse();
                Ok(vec![P2pMessage::Headers(headers)])
            }
            P2pMessage::Headers(headers) => {
                if headers.len() > MAX_HEADERS_PER_MSG {
                    self.ctx.penalize_peer(
                        self.peer_addr,
                        PENALTY_MESSAGE_BOUNDS,
                        "headers message exceeded limit",
                    );
                    return Err(P2pError::MessageBoundExceeded {
                        field: "headers",
                        len: headers.len(),
                        max: MAX_HEADERS_PER_MSG,
                    });
                }
                let engine = self.ctx.consensus_manager.engine();
                let scratchpad = match engine.epoch_scratchpad(engine.epoch_seed()) {
                    Ok(sp) => sp,
                    Err(_) => return Ok(Vec::new()),
                };
                for header in headers {
                    if header.hash != jio_consensus_core::hashing::header::hash(&header) {
                        let outcome = self.ctx.penalize_peer(
                            self.peer_addr,
                            PENALTY_INVALID_HEADER,
                            "header hash mismatch",
                        );
                        if outcome.should_ban {
                            return Err(P2pError::PeerMisbehaving {
                                addr: self.peer_addr,
                                score: outcome.total_score,
                            });
                        }
                        return Ok(Vec::new());
                    }
                    if engine.has_block(&header.hash).unwrap_or(false) {
                        continue;
                    }
                    if let Err(err) = validate_header_pow(&header, Arc::clone(&scratchpad)) {
                        let (points, reason) = consensus_error_penalty(&err);
                        if points > 0 {
                            let outcome = self.ctx.penalize_peer(self.peer_addr, points, reason);
                            if outcome.should_ban {
                                return Err(P2pError::PeerMisbehaving {
                                    addr: self.peer_addr,
                                    score: outcome.total_score,
                                });
                            }
                        }
                        return Ok(Vec::new());
                    }
                }
                Ok(Vec::new())
            }
            P2pMessage::RequestBlockLocator { high_hash, limit } => {
                let engine = self.ctx.consensus_manager.engine();
                let start = if engine.has_block(&high_hash).unwrap_or(false) {
                    high_hash
                } else {
                    self.ctx.consensus_manager.params().genesis.hash
                };
                let effective_limit = (limit as usize).min(MAX_BLOCK_LOCATOR_HASHES);
                let locator = ibd::build_exponential_locator(start, effective_limit, |h| {
                    engine
                        .get_header(h)
                        .ok()
                        .flatten()
                        .and_then(|hdr| hdr.direct_parents().first().copied())
                });
                Ok(vec![P2pMessage::BlockLocator(locator)])
            }
            P2pMessage::PruningPointUtxoChunk { .. } => {
                // Legacy FIFO `QuHashSnapshot` does not match the active `LtHash`
                // `utxo_commitment` scheme (CONS-008 / SEC-004 P1 #2). Ignore unverified
                // legacy chunks with PENALTY_NONE so honest peers are not banned while
                // LtHash pruning-point snapshot sync is deferred.
                Ok(Vec::new())
            }
            _ => Ok(Vec::new()),
        }
    }
}
