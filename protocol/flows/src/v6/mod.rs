use std::net::SocketAddr;
use std::sync::Arc;

use jio_consensus_core::api::ConsensusApi;
use jio_database::KeyValueStore;
use jio_p2p::common::{MAX_ANTICONE_HASHES, P2pError};
use jio_p2p::core::P2pMessage;

use crate::flow_context::FlowContext;
use crate::flow_trait::Flow;
use crate::v5::V5FlowRouter;

/// v6 protocol flow processor extending v5 with pruning point & anticone synchronization.
pub struct V6FlowRouter<S: KeyValueStore> {
    ctx: Arc<FlowContext<S>>,
    v5: V5FlowRouter<S>,
}

impl<S: KeyValueStore> V6FlowRouter<S> {
    pub fn new(ctx: Arc<FlowContext<S>>, peer_addr: SocketAddr) -> Self {
        let v5 = V5FlowRouter::new(Arc::clone(&ctx), peer_addr);
        Self { ctx, v5 }
    }
}

impl<S: KeyValueStore + 'static> Flow for V6FlowRouter<S> {
    fn name(&self) -> &'static str {
        "v6-flow-router"
    }

    fn handle_message(&self, msg: P2pMessage) -> Result<Vec<P2pMessage>, P2pError> {
        match msg {
            P2pMessage::RequestPruningPointAndAnticone { .. } => {
                let pruning_point = self.ctx.consensus_manager.engine().pruning_point();
                let mut tips = self.ctx.consensus_manager.get_tips().unwrap_or_default();
                tips.truncate(MAX_ANTICONE_HASHES);
                Ok(vec![P2pMessage::PruningPointAndAnticone {
                    pruning_point,
                    anticone: tips,
                }])
            }
            other => self.v5.handle_message(other),
        }
    }
}
