pub mod ibd;

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;

use jio_consensus_core::block::Block;
use jio_consensus_core::quhash::QuHash;
use jio_core::time::unix_now as unix_now_ms;
use jio_database::KeyValueStore;
use jio_p2p::common::{NetAddress, P2pError};
use jio_p2p::core::P2pMessage;

use crate::flow_context::FlowContext;
use crate::flow_trait::Flow;

/// v5 protocol flow processor handling ping, address exchange, block relay, tx relay, orphan resolution, and IBD.
pub struct V5FlowRouter<S: KeyValueStore> {
    ctx: Arc<FlowContext<S>>,
    peer_addr: SocketAddr,
}

impl<S: KeyValueStore> V5FlowRouter<S> {
    pub fn new(ctx: Arc<FlowContext<S>>, peer_addr: SocketAddr) -> Self {
        Self { ctx, peer_addr }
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
                Err(jio_consensus::errors::ConsensusError::MissingParent(parent)) => {
                    if let Ok(mut orphans) = self.ctx.orphans.write() {
                        orphans.insert(blk);
                    }
                    requests.push(P2pMessage::RequestBlock { hash: parent });
                }
                Err(jio_consensus::errors::ConsensusError::DuplicateBlock(_)) => {}
                Err(_) => {}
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
                let sock_addrs: Vec<SocketAddr> =
                    addrs.into_iter().map(|a| a.to_socket_addr()).collect();
                let _ = self.ctx.address_manager.add_addresses(&sock_addrs);
                Ok(Vec::new())
            }
            P2pMessage::InvRelayBlock { hash } => {
                if self.ctx.consensus_manager.has_block(&hash).unwrap_or(false) {
                    Ok(Vec::new())
                } else {
                    Ok(vec![P2pMessage::RequestBlock { hash }])
                }
            }
            P2pMessage::RequestBlock { hash } => {
                if let Ok(Some(block)) = self.ctx.consensus_manager.get_block(hash) {
                    Ok(vec![P2pMessage::Block(block)])
                } else {
                    Ok(Vec::new())
                }
            }
            P2pMessage::Block(block) => self.handle_block(block),
            P2pMessage::InvTransactions { ids } => {
                let pool = self
                    .ctx
                    .mempool
                    .read()
                    .map_err(|_| P2pError::LockPoisoned)?;
                let missing: Vec<_> = ids.into_iter().filter(|id| !pool.contains(id)).collect();
                if missing.is_empty() {
                    Ok(Vec::new())
                } else {
                    Ok(vec![P2pMessage::RequestTransactions { ids: missing }])
                }
            }
            P2pMessage::RequestTransactions { ids } => {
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
                let mut pool = self
                    .ctx
                    .mempool
                    .write()
                    .map_err(|_| P2pError::LockPoisoned)?;
                if pool.insert(tx, 1_000, 1_000).is_ok() {
                    self.ctx.hub.broadcast(
                        &P2pMessage::InvTransactions { ids: vec![id] },
                        Some(self.peer_addr),
                    );
                }
                Ok(Vec::new())
            }
            P2pMessage::RequestBlockLocator { high_hash, .. } => {
                let mut locator = Vec::new();
                if self
                    .ctx
                    .consensus_manager
                    .has_block(&high_hash)
                    .unwrap_or(false)
                {
                    locator.push(high_hash);
                } else {
                    locator.push(self.ctx.consensus_manager.params().genesis.hash);
                }
                Ok(vec![P2pMessage::BlockLocator(locator)])
            }
            P2pMessage::PruningPointUtxoChunk {
                snapshot: Some(snap),
                ..
            } => {
                if let Ok(Some(vs)) = self.ctx.consensus_manager.engine().get_virtual_state() {
                    let _ = QuHash::from_verified_snapshot(snap, &vs.utxo_commitment);
                }
                Ok(Vec::new())
            }
            _ => Ok(Vec::new()),
        }
    }
}
