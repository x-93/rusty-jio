use jio_connectionmanager::ConnectionManager;
use jio_database::KeyValueStore;
use jio_rpc_core::model::RpcPeerInfo;

pub fn collect_peer_info<S: KeyValueStore>(cm: &ConnectionManager<S>) -> Vec<RpcPeerInfo> {
    cm.connected_peers()
        .into_iter()
        .map(|p| RpcPeerInfo {
            address: p.addr.to_string(),
            is_outbound: p.is_outbound,
            user_agent: p.user_agent,
            protocol_version: p.protocol_version,
        })
        .collect()
}
