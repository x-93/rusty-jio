use std::sync::Arc;
use std::thread::JoinHandle;
use tokio::sync::RwLock as TokioRwLock;
use jio_consensus_core::api::ConsensusApi;

pub trait ConsensusCtl: Send + Sync {
    fn start(&self) -> Vec<JoinHandle<()>>;
    fn stop(&self);
    fn make_active(&self);
    fn delete(&self);
}

pub type DynConsensusCtl = Arc<dyn ConsensusCtl>;

#[derive(Clone)]
pub struct ConsensusInstance {
    pub session_lock: Arc<TokioRwLock<()>>,
    pub consensus: Arc<dyn ConsensusApi>,
}

impl ConsensusInstance {
    pub fn new(session_lock: Arc<TokioRwLock<()>>, consensus: Arc<dyn ConsensusApi>) -> Self {
        Self { session_lock, consensus }
    }
}

pub trait ConsensusFactory: Send + Sync {
    fn new_active_consensus(&self) -> (ConsensusInstance, DynConsensusCtl);
    fn new_staging_consensus(&self) -> (ConsensusInstance, DynConsensusCtl);
}

pub struct ConsensusManager {
    factory: Arc<dyn ConsensusFactory>,
    current_consensus: Arc<parking_lot::RwLock<Option<ConsensusInstance>>>,
}

impl ConsensusManager {
    pub fn new(factory: Arc<dyn ConsensusFactory>) -> Self {
        Self {
            factory,
            current_consensus: Arc::new(parking_lot::RwLock::new(None)),
        }
    }

    pub fn consensus(&self) -> Option<ConsensusInstance> {
        self.current_consensus.read().clone()
    }

    pub fn new_active_consensus(&self) -> (ConsensusInstance, DynConsensusCtl) {
        let (instance, ctl) = self.factory.new_active_consensus();
        *self.current_consensus.write() = Some(instance.clone());
        (instance, ctl)
    }

    pub fn new_staging_consensus(&self) -> (ConsensusInstance, DynConsensusCtl) {
        self.factory.new_staging_consensus()
    }
}
