//! P2P protocol flows (v5/v6) for `rusty-jio`.

pub mod flow_context;
pub mod flow_trait;
pub mod v5;
pub mod v6;

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::sync::{Arc, RwLock};

    use jio_addressmanager::AddressManager;
    use jio_consensus::consensus::ConsensusEngine;
    use jio_consensus_core::config::params::NetworkParams;
    use jio_consensus_core::network::{NetworkId, NetworkType};
    use jio_consensusmanager::ConsensusManager;
    use jio_database::MemoryStore;
    use jio_mining::mempool::Mempool;
    use jio_p2p::core::P2pMessage;
    use jio_p2p::core::hub::Hub;

    use crate::flow_context::FlowContext;
    use crate::flow_trait::Flow;
    use crate::v6::V6FlowRouter;

    #[test]
    fn v6_flow_handles_ping_and_pruning_anticone() {
        let db = Arc::new(MemoryStore::default());
        let params = NetworkParams::from_network(NetworkId::new(NetworkType::Devnet));
        let genesis = params.genesis.hash;
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let cm = Arc::new(ConsensusManager::new(engine, None, None));
        let mempool = Arc::new(RwLock::new(Mempool::new(500_000, 1)));
        let addr_mgr = Arc::new(AddressManager::new(db, 64));
        let hub = Arc::new(Hub::new(16));
        let ctx = Arc::new(FlowContext::new(cm, mempool, addr_mgr, hub));

        let peer: SocketAddr = "127.0.0.1:16111".parse().unwrap();
        let router = V6FlowRouter::new(ctx, peer);

        let pong = router
            .handle_message(P2pMessage::Ping { nonce: 99 })
            .unwrap();
        assert!(matches!(pong.as_slice(), [P2pMessage::Pong { nonce: 99 }]));

        let pp = router
            .handle_message(P2pMessage::RequestPruningPointAndAnticone {
                pruning_point: genesis,
            })
            .unwrap();
        assert!(matches!(
            pp.as_slice(),
            [P2pMessage::PruningPointAndAnticone { pruning_point, anticone }]
                if *pruning_point == genesis && anticone == &[genesis]
        ));
    }
}
