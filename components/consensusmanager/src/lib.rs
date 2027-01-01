//! Coordinates active consensus instances, index updates, and notifications.

pub mod batch;
pub mod session;

use std::sync::{Arc, RwLock};

use jio_consensus::consensus::ConsensusEngine;
use jio_consensus::errors::ConsensusError;
use jio_consensus_core::api::DynConsensus;
use jio_consensus_core::block::Block;
use jio_consensus_core::blockstatus::BlockStatus;
use jio_consensus_core::config::params::Params;
use jio_consensus_core::header::Header;
use jio_consensus_notify::notification::Notification;
use jio_database::KeyValueStore;
use jio_hashes::Hash;
use jio_index_processor::IndexProcessor;
use jio_mining::mempool::Mempool;
use jio_notify::notifier::NotificationHub;
use jio_notify::scope::Scope;

use crate::batch::ConsensusBatch;
use crate::session::ConsensusSession;

/// Top-level coordinator wrapping [`ConsensusEngine`], optional [`IndexProcessor`],
/// optional [`Mempool`] pruning, and [`NotificationHub`].
pub struct ConsensusManager<S: KeyValueStore> {
    engine: Arc<ConsensusEngine<S>>,
    index_processor: Option<Arc<IndexProcessor<S>>>,
    mempool: Option<Arc<RwLock<Mempool>>>,
    notifier: Option<Arc<NotificationHub>>,
}

impl<S: KeyValueStore> ConsensusManager<S> {
    pub fn new(
        engine: Arc<ConsensusEngine<S>>,
        index_processor: Option<Arc<IndexProcessor<S>>>,
        notifier: Option<Arc<NotificationHub>>,
    ) -> Self {
        Self {
            engine,
            index_processor,
            mempool: None,
            notifier,
        }
    }

    /// Attaches a [`Mempool`] so confirmed transactions are pruned automatically on block acceptance.
    pub fn with_mempool(mut self, mempool: Arc<RwLock<Mempool>>) -> Self {
        self.mempool = Some(mempool);
        self
    }

    pub fn engine(&self) -> &Arc<ConsensusEngine<S>> {
        &self.engine
    }

    /// Returns a [`DynConsensus`] trait-object handle to the underlying [`ConsensusEngine`].
    pub fn consensus(&self) -> DynConsensus
    where
        S: 'static,
    {
        Arc::clone(&self.engine) as DynConsensus
    }

    pub fn session(&self) -> ConsensusSession<S> {
        ConsensusSession::new(Arc::clone(&self.engine))
    }

    pub fn batch(&self) -> ConsensusBatch<'_, S> {
        ConsensusBatch::new(self)
    }

    pub fn notifier(&self) -> Option<&Arc<NotificationHub>> {
        self.notifier.as_ref()
    }

    pub fn notify_new_block_template(&self) {
        if let Some(ref hub) = self.notifier {
            hub.notify(&Scope::NewBlockTemplate, Notification::NewBlockTemplate);
        }
    }

    pub fn submit_block(&self, block: &Block) -> Result<Hash, ConsensusError> {
        let hash = self.engine.submit_block(block)?;
        let mut utxo_change_counts: Option<(usize, usize)> = None;
        if let Some(ref idx) = self.index_processor
            && let Some(diff) = self.engine.get_utxo_diff(hash)?
        {
            utxo_change_counts = Some((diff.add.len(), diff.remove.len()));
            idx.process_utxo_diff(&diff)?;
        }
        let accepted_tx_ids: Vec<Hash> = block
            .transactions
            .iter()
            .map(jio_consensus_core::hashing::tx::id)
            .collect();
        if let Some(ref mempool) = self.mempool
            && let Ok(mut guard) = mempool.write()
        {
            guard.remove_transactions(&accepted_tx_ids);
        }
        if let Some(ref hub) = self.notifier {
            hub.notify(&Scope::BlockAdded, Notification::BlockAdded { hash });
            hub.notify(&Scope::NewBlockTemplate, Notification::NewBlockTemplate);
            if let Ok(Some(vs)) = self.engine.get_virtual_state() {
                hub.notify(
                    &Scope::VirtualDaaScoreChanged,
                    Notification::VirtualDaaScoreChanged {
                        virtual_daa_score: vs.daa_score,
                    },
                );
                hub.notify(
                    &Scope::SinkBlueScoreChanged,
                    Notification::SinkBlueScoreChanged {
                        sink_blue_score: vs.ghostdag_data.blue_score,
                    },
                );
            }
            hub.notify(
                &Scope::VirtualChainChanged,
                Notification::VirtualChainChanged {
                    added_chain_block_hashes: vec![hash],
                    removed_chain_block_hashes: Vec::new(),
                    accepted_transaction_ids: accepted_tx_ids,
                },
            );
            if let Some((added, removed)) = utxo_change_counts {
                hub.notify(
                    &Scope::UtxosChanged,
                    Notification::UtxosChanged { added, removed },
                );
            }
        }
        Ok(hash)
    }

    pub fn has_block(&self, hash: &Hash) -> Result<bool, ConsensusError> {
        self.engine.has_block(hash)
    }

    pub fn get_header(&self, hash: Hash) -> Result<Option<Header>, ConsensusError> {
        self.engine.get_header(hash)
    }

    pub fn get_block(&self, hash: Hash) -> Result<Option<Block>, ConsensusError> {
        self.engine.get_block(hash)
    }

    pub fn get_tips(&self) -> Result<Vec<Hash>, ConsensusError> {
        self.engine.get_tips()
    }

    pub fn get_block_status(&self, hash: Hash) -> Result<Option<BlockStatus>, ConsensusError> {
        self.engine.get_block_status(hash)
    }

    pub fn params(&self) -> &Params {
        self.engine.params()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_consensus_core::config::params::Params;
    use jio_consensus_core::network::{NetworkId, NetworkType};
    use jio_database::MemoryStore;

    #[test]
    fn consensus_manager_exposes_genesis_and_session() {
        let params = Params::from(NetworkId::new(NetworkType::Devnet));
        let genesis = params.genesis.hash;
        let engine = Arc::new(ConsensusEngine::new(params, MemoryStore::default()).unwrap());
        let hub = Arc::new(NotificationHub::new());
        let (_id, rx) = hub.subscribe(Scope::BlockAdded, 16);
        let mgr = ConsensusManager::new(engine, None, Some(hub));

        assert!(mgr.has_block(&genesis).unwrap());
        assert_eq!(mgr.get_tips().unwrap(), vec![genesis]);
        assert!(rx.try_recv().is_err());
    }
}
