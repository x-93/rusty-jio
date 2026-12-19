use std::sync::Arc;

use jio_daemon::{DaemonError, JiopadNode, NodeConfig};
use jio_database::MemoryStore;
use jio_rpc_core::RpcApi;
use jio_wrpc_server::{WrpcEncoding, WrpcServer};

use crate::args::Args;

pub fn build_node(args: &Args) -> Result<JiopadNode<MemoryStore>, DaemonError> {
    let config = NodeConfig {
        network: args.network,
        enable_utxo_index: args.utxoindex,
        ..NodeConfig::default()
    };
    JiopadNode::new_in_memory(config)
}

pub fn build_wrpc_server(node: &JiopadNode<MemoryStore>, encoding: WrpcEncoding) -> WrpcServer {
    let rpc: Arc<dyn RpcApi> = Arc::clone(&node.rpc) as Arc<dyn RpcApi>;
    WrpcServer::new(rpc, encoding)
}
