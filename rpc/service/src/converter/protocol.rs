use jio_connectionmanager::ConnectionManager;
use jio_core::time::unix_now as unix_now_ms;
use jio_database::KeyValueStore;
use jio_rpc_core::model::RpcPeerInfo;

pub fn collect_peer_info<S: KeyValueStore>(cm: &ConnectionManager<S>) -> Vec<RpcPeerInfo> {
    let now_ms = unix_now_ms();
    cm.connected_peers()
        .into_iter()
        .map(|p| {
            let id: String = p.id.iter().map(|b| format!("{b:02x}")).collect();
            RpcPeerInfo {
                id,
                address: p.addr.to_string(),
                is_outbound: p.is_outbound,
                user_agent: p.user_agent,
                protocol_version: p.protocol_version,
                time_offset: p.time_offset,
                last_ping_duration: p.last_ping_duration,
                is_ibd_peer: p.is_ibd_peer,
                time_connected: now_ms.saturating_sub(p.connected_at_ms),
            }
        })
        .collect()
}
