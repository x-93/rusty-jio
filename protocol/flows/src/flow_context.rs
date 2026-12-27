use std::net::SocketAddr;
use std::sync::{Arc, RwLock};

use jio_addressmanager::AddressManager;
use jio_consensusmanager::ConsensusManager;
use jio_database::KeyValueStore;
use jio_mining::mempool::Mempool;
use jio_p2p::core::hub::Hub;
use jio_p2p::core::peer::{PeerScorer, PenaltyOutcome};

use crate::flowcontext::orphans::OrphanBlockPool;

/// Default peer ban duration when the misbehavior score threshold is reached (1 hour).
pub const DEFAULT_BAN_DURATION_MS: u64 = 60 * 60 * 1_000;

/// Shared node state accessible to all P2P protocol flows.
pub struct FlowContext<S: KeyValueStore> {
    pub consensus_manager: Arc<ConsensusManager<S>>,
    pub mempool: Arc<RwLock<Mempool>>,
    pub address_manager: Arc<AddressManager<S>>,
    pub hub: Arc<Hub>,
    pub peer_scorer: Arc<PeerScorer>,
    pub orphans: RwLock<OrphanBlockPool>,
}

impl<S: KeyValueStore> FlowContext<S> {
    pub fn new(
        consensus_manager: Arc<ConsensusManager<S>>,
        mempool: Arc<RwLock<Mempool>>,
        address_manager: Arc<AddressManager<S>>,
        hub: Arc<Hub>,
    ) -> Self {
        Self {
            consensus_manager,
            mempool,
            address_manager,
            hub,
            peer_scorer: Arc::new(PeerScorer::default()),
            orphans: RwLock::new(OrphanBlockPool::new(512)),
        }
    }

    /// Records a misbehavior penalty for `addr` and bans its IP if the threshold is reached.
    pub fn penalize_peer(&self, addr: SocketAddr, points: u32, reason: &str) -> PenaltyOutcome {
        let outcome = self.peer_scorer.record_penalty(addr, points);
        if outcome.should_ban {
            let _ = self
                .address_manager
                .ban(addr.ip(), DEFAULT_BAN_DURATION_MS, reason);
        }
        outcome
    }
}
