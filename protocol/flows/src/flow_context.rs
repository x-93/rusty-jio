use std::sync::{Arc, RwLock};

use jio_addressmanager::AddressManager;
use jio_consensusmanager::ConsensusManager;
use jio_database::KeyValueStore;
use jio_mining::mempool::Mempool;
use jio_p2p::core::hub::Hub;

use crate::flowcontext::orphans::OrphanBlockPool;

/// Shared node state accessible to all P2P protocol flows.
pub struct FlowContext<S: KeyValueStore> {
    pub consensus_manager: Arc<ConsensusManager<S>>,
    pub mempool: Arc<RwLock<Mempool>>,
    pub address_manager: Arc<AddressManager<S>>,
    pub hub: Arc<Hub>,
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
            orphans: RwLock::new(OrphanBlockPool::new(512)),
        }
    }
}
