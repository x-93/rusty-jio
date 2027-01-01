//! Real Kaspa-compatible `protowire.RPC/MessageStream` gRPC server over HTTP/2 (`tonic`).

use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use futures::Stream;
use jio_consensus_notify::notification::Notification;
use jio_grpc_core::convert::{
    block_to_proto, fee_estimate_to_proto, mempool_entry_to_proto, parse_hash, peer_info_to_proto,
    proto_to_block, proto_to_tx, rpc_error_to_proto, utxos_to_proto,
};
use jio_grpc_core::protowire::{
    self, JiopadMessage, RpcNotifyCommand, jiopad_message::Payload, rpc_server,
    submit_block_response_message::RejectReason,
};
use jio_notify::notifier::{ListenerId, NotificationHub};
use jio_notify::scope::Scope;
use jio_rpc_core::model::{
    EstimateNetworkHashesPerSecondRequest, GetBalancesByAddressesRequest, GetBlockRequest,
    GetBlockTemplateRequest, GetBlocksRequest, GetMempoolEntriesRequest,
    GetUtxosByAddressesRequest, SubmitBlockRequest, SubmitTransactionRequest,
};
use jio_rpc_core::{RpcApi, RpcError};
use jio_utils::channel::Receiver;
use tokio::sync::mpsc;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status, Streaming};

const OUTBOUND_CHANNEL_CAP: usize = 256;
const NOTIFY_CHANNEL_CAP: usize = 256;
const NOTIFY_POLL_INTERVAL: Duration = Duration::from_millis(15);

/// `tonic`-backed `protowire.RPC` service implementation.
pub struct ProtowireGrpcService {
    service: Arc<dyn RpcApi>,
    notifier: Option<Arc<NotificationHub>>,
    on_request: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl ProtowireGrpcService {
    pub fn new(service: Arc<dyn RpcApi>, notifier: Option<Arc<NotificationHub>>) -> Self {
        Self {
            service,
            notifier,
            on_request: None,
        }
    }

    pub fn with_on_request(mut self, cb: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.on_request = Some(cb);
        self
    }

    /// Serves `protowire.RPC/MessageStream` on `addr` until `shutdown_rx` resolves.
    pub async fn serve_until(
        self,
        addr: SocketAddr,
        shutdown_rx: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<(), tonic::transport::Error> {
        tonic::transport::Server::builder()
            .add_service(rpc_server::RpcServer::new(self))
            .serve_with_shutdown(addr, async move {
                let _ = shutdown_rx.await;
            })
            .await
    }
}

struct SubscriptionSlot {
    id: ListenerId,
    rx: Receiver<Notification>,
}

#[derive(Default)]
struct ConnectionSubscriptions {
    new_block_template: Option<SubscriptionSlot>,
    block_added: Option<SubscriptionSlot>,
    virtual_daa_score_changed: Option<SubscriptionSlot>,
    virtual_chain_changed: Option<SubscriptionSlot>,
    include_accepted_tx_ids: bool,
    vsp_blue_score_changed: Option<SubscriptionSlot>,
    utxos_changed: Option<SubscriptionSlot>,
}

impl ConnectionSubscriptions {
    fn update_scope(
        slot: &mut Option<SubscriptionSlot>,
        hub: Option<&Arc<NotificationHub>>,
        scope: Scope,
        command: i32,
    ) {
        let Some(hub) = hub else {
            return;
        };
        if command == RpcNotifyCommand::NotifyStop as i32 {
            if let Some(prev) = slot.take() {
                hub.unsubscribe(prev.id);
            }
        } else if slot.is_none() {
            let (id, rx) = hub.subscribe(scope, NOTIFY_CHANNEL_CAP);
            *slot = Some(SubscriptionSlot { id, rx });
        }
    }

    fn unsubscribe_all(&mut self, hub: Option<&Arc<NotificationHub>>) {
        let Some(hub) = hub else {
            return;
        };
        for slot in [
            &mut self.new_block_template,
            &mut self.block_added,
            &mut self.virtual_daa_score_changed,
            &mut self.virtual_chain_changed,
            &mut self.vsp_blue_score_changed,
            &mut self.utxos_changed,
        ] {
            if let Some(s) = slot.take() {
                hub.unsubscribe(s.id);
            }
        }
    }
}

#[tonic::async_trait]
impl rpc_server::Rpc for ProtowireGrpcService {
    type MessageStreamStream =
        Pin<Box<dyn Stream<Item = Result<JiopadMessage, Status>> + Send + 'static>>;

    async fn message_stream(
        &self,
        request: Request<Streaming<JiopadMessage>>,
    ) -> Result<Response<Self::MessageStreamStream>, Status> {
        let mut inbound = request.into_inner();
        let (out_tx, out_rx) = mpsc::channel::<Result<JiopadMessage, Status>>(OUTBOUND_CHANNEL_CAP);
        let service = Arc::clone(&self.service);
        let notifier = self.notifier.clone();
        let on_request = self.on_request.clone();

        tokio::spawn(async move {
            let mut subs = ConnectionSubscriptions::default();
            let mut notify_tick = tokio::time::interval(NOTIFY_POLL_INTERVAL);
            notify_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

            loop {
                tokio::select! {
                    maybe_msg = inbound.next() => {
                        match maybe_msg {
                            Some(Ok(msg)) => {
                                if let Some(ref cb) = on_request {
                                    cb();
                                }
                                let msg_id = msg.id;
                                let Some(payload) = msg.payload else {
                                    continue;
                                };
                                let resp_payload = handle_payload(
                                    payload,
                                    &service,
                                    notifier.as_ref(),
                                    &mut subs,
                                ).await;
                                if let Some(p) = resp_payload {
                                    let out = JiopadMessage {
                                        id: msg_id,
                                        payload: Some(p),
                                    };
                                    if out_tx.send(Ok(out)).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            Some(Err(status)) => {
                                let _ = out_tx.send(Err(status)).await;
                                break;
                            }
                            None => break,
                        }
                    }
                    _ = notify_tick.tick() => {
                        if !drain_notifications(&service, &mut subs, &out_tx).await {
                            break;
                        }
                    }
                }
            }

            subs.unsubscribe_all(notifier.as_ref());
        });

        Ok(Response::new(Box::pin(ReceiverStream::new(out_rx))))
    }
}

async fn drain_notifications(
    service: &Arc<dyn RpcApi>,
    subs: &mut ConnectionSubscriptions,
    out_tx: &mpsc::Sender<Result<JiopadMessage, Status>>,
) -> bool {
    if let Some(ref slot) = subs.new_block_template {
        while let Ok(note) = slot.rx.try_recv() {
            if matches!(note, Notification::NewBlockTemplate) {
                let msg = JiopadMessage {
                    id: 0,
                    payload: Some(Payload::NewBlockTemplateNotification(
                        protowire::NewBlockTemplateNotificationMessage {},
                    )),
                };
                if out_tx.send(Ok(msg)).await.is_err() {
                    return false;
                }
            }
        }
    }

    if let Some(ref slot) = subs.block_added {
        while let Ok(note) = slot.rx.try_recv() {
            if let Notification::BlockAdded { hash } = note {
                let svc = Arc::clone(service);
                let block_res = tokio::task::spawn_blocking(move || {
                    svc.get_block(GetBlockRequest {
                        hash,
                        include_transactions: true,
                    })
                })
                .await;
                if let Ok(Ok(resp)) = block_res
                    && let Some(blk) = resp.block
                {
                    let proto_blk = block_to_proto(&blk, resp.verbose_data.as_ref(), None);
                    let msg = JiopadMessage {
                        id: 0,
                        payload: Some(Payload::BlockAddedNotification(
                            protowire::BlockAddedNotificationMessage {
                                block: Some(proto_blk),
                            },
                        )),
                    };
                    if out_tx.send(Ok(msg)).await.is_err() {
                        return false;
                    }
                }
            }
        }
    }

    if let Some(ref slot) = subs.virtual_daa_score_changed {
        while let Ok(note) = slot.rx.try_recv() {
            if let Notification::VirtualDaaScoreChanged { virtual_daa_score } = note {
                let msg = JiopadMessage {
                    id: 0,
                    payload: Some(Payload::VirtualDaaScoreChangedNotification(
                        protowire::VirtualDaaScoreChangedNotificationMessage {
                            virtual_daa_score,
                        },
                    )),
                };
                if out_tx.send(Ok(msg)).await.is_err() {
                    return false;
                }
            }
        }
    }

    if let Some(ref slot) = subs.virtual_chain_changed {
        while let Ok(note) = slot.rx.try_recv() {
            if let Notification::VirtualChainChanged {
                added_chain_block_hashes,
                removed_chain_block_hashes,
                accepted_transaction_ids,
            } = note
            {
                let accepted = if subs.include_accepted_tx_ids {
                    added_chain_block_hashes
                        .first()
                        .map(|accepting| {
                            vec![protowire::RpcAcceptedTransactionIds {
                                accepting_block_hash: accepting.to_string(),
                                accepted_transaction_ids: accepted_transaction_ids
                                    .iter()
                                    .map(ToString::to_string)
                                    .collect(),
                            }]
                        })
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let msg = JiopadMessage {
                    id: 0,
                    payload: Some(Payload::VirtualChainChangedNotification(
                        protowire::VirtualChainChangedNotificationMessage {
                            removed_chain_block_hashes: removed_chain_block_hashes
                                .iter()
                                .map(ToString::to_string)
                                .collect(),
                            added_chain_block_hashes: added_chain_block_hashes
                                .iter()
                                .map(ToString::to_string)
                                .collect(),
                            accepted_transaction_ids: accepted,
                        },
                    )),
                };
                if out_tx.send(Ok(msg)).await.is_err() {
                    return false;
                }
            }
        }
    }

    if let Some(ref slot) = subs.vsp_blue_score_changed {
        while let Ok(note) = slot.rx.try_recv() {
            if let Notification::SinkBlueScoreChanged { sink_blue_score } = note {
                let msg = JiopadMessage {
                    id: 0,
                    payload: Some(Payload::VirtualSelectedParentBlueScoreChangedNotification(
                        protowire::VirtualSelectedParentBlueScoreChangedNotificationMessage {
                            virtual_selected_parent_blue_score: sink_blue_score,
                        },
                    )),
                };
                if out_tx.send(Ok(msg)).await.is_err() {
                    return false;
                }
            }
        }
    }

    if let Some(ref slot) = subs.utxos_changed {
        while let Ok(note) = slot.rx.try_recv() {
            if matches!(note, Notification::UtxosChanged { .. }) {
                let msg = JiopadMessage {
                    id: 0,
                    payload: Some(Payload::UtxosChangedNotification(
                        protowire::UtxosChangedNotificationMessage {
                            added: Vec::new(),
                            removed: Vec::new(),
                        },
                    )),
                };
                if out_tx.send(Ok(msg)).await.is_err() {
                    return false;
                }
            }
        }
    }

    true
}

async fn handle_payload(
    payload: Payload,
    service: &Arc<dyn RpcApi>,
    notifier: Option<&Arc<NotificationHub>>,
    subs: &mut ConnectionSubscriptions,
) -> Option<Payload> {
    match payload {
        Payload::NotifyNewBlockTemplateRequest(r) => {
            ConnectionSubscriptions::update_scope(
                &mut subs.new_block_template,
                notifier,
                Scope::NewBlockTemplate,
                r.command,
            );
            Some(Payload::NotifyNewBlockTemplateResponse(
                protowire::NotifyNewBlockTemplateResponseMessage { error: None },
            ))
        }
        Payload::NotifyBlockAddedRequest(r) => {
            ConnectionSubscriptions::update_scope(
                &mut subs.block_added,
                notifier,
                Scope::BlockAdded,
                r.command,
            );
            Some(Payload::NotifyBlockAddedResponse(
                protowire::NotifyBlockAddedResponseMessage { error: None },
            ))
        }
        Payload::NotifyVirtualDaaScoreChangedRequest(r) => {
            ConnectionSubscriptions::update_scope(
                &mut subs.virtual_daa_score_changed,
                notifier,
                Scope::VirtualDaaScoreChanged,
                r.command,
            );
            Some(Payload::NotifyVirtualDaaScoreChangedResponse(
                protowire::NotifyVirtualDaaScoreChangedResponseMessage { error: None },
            ))
        }
        Payload::NotifyVirtualChainChangedRequest(r) => {
            subs.include_accepted_tx_ids = r.include_accepted_transaction_ids;
            ConnectionSubscriptions::update_scope(
                &mut subs.virtual_chain_changed,
                notifier,
                Scope::VirtualChainChanged,
                r.command,
            );
            Some(Payload::NotifyVirtualChainChangedResponse(
                protowire::NotifyVirtualChainChangedResponseMessage { error: None },
            ))
        }
        Payload::NotifyVirtualSelectedParentBlueScoreChangedRequest(r) => {
            ConnectionSubscriptions::update_scope(
                &mut subs.vsp_blue_score_changed,
                notifier,
                Scope::SinkBlueScoreChanged,
                r.command,
            );
            Some(Payload::NotifyVirtualSelectedParentBlueScoreChangedResponse(
                protowire::NotifyVirtualSelectedParentBlueScoreChangedResponseMessage {
                    error: None,
                },
            ))
        }
        Payload::NotifyUtxosChangedRequest(r) => {
            ConnectionSubscriptions::update_scope(
                &mut subs.utxos_changed,
                notifier,
                Scope::UtxosChanged,
                r.command,
            );
            Some(Payload::NotifyUtxosChangedResponse(
                protowire::NotifyUtxosChangedResponseMessage { error: None },
            ))
        }
        Payload::StopNotifyingUtxosChangedRequest(_) => {
            ConnectionSubscriptions::update_scope(
                &mut subs.utxos_changed,
                notifier,
                Scope::UtxosChanged,
                RpcNotifyCommand::NotifyStop as i32,
            );
            Some(Payload::StopNotifyingUtxosChangedResponse(
                protowire::StopNotifyingUtxosChangedResponseMessage { error: None },
            ))
        }
        other => {
            let svc = Arc::clone(service);
            tokio::task::spawn_blocking(move || dispatch_sync_payload(other, &*svc))
                .await
                .ok()
                .flatten()
        }
    }
}

fn dispatch_sync_payload(payload: Payload, service: &dyn RpcApi) -> Option<Payload> {
    match payload {
        Payload::PingRequest(_) => {
            let error = service.ping().err().map(|e| rpc_error_to_proto(&e));
            Some(Payload::PingResponse(protowire::PingResponseMessage {
                error,
            }))
        }
        Payload::GetInfoRequest(_) => {
            let resp = match service.get_info() {
                Ok(info) => protowire::GetInfoResponseMessage {
                    p2p_id: info.p2p_id,
                    mempool_size: info.mempool_size,
                    server_version: info.server_version,
                    is_utxo_indexed: info.is_utxo_indexed,
                    is_synced: info.is_synced,
                    has_notify_command: true,
                    has_message_id: true,
                    error: None,
                },
                Err(e) => protowire::GetInfoResponseMessage {
                    error: Some(rpc_error_to_proto(&e)),
                    ..Default::default()
                },
            };
            Some(Payload::GetInfoResponse(resp))
        }
        Payload::GetCurrentNetworkRequest(_) => {
            let resp = match service.get_block_dag_info() {
                Ok(dag) => protowire::GetCurrentNetworkResponseMessage {
                    current_network: dag.network_name,
                    error: None,
                },
                Err(e) => protowire::GetCurrentNetworkResponseMessage {
                    current_network: String::new(),
                    error: Some(rpc_error_to_proto(&e)),
                },
            };
            Some(Payload::GetCurrentNetworkResponse(resp))
        }
        Payload::GetBlockTemplateRequest(r) => {
            let resp = match service.get_block_template(GetBlockTemplateRequest {
                pay_address: r.pay_address,
                extra_data: r.extra_data.into_bytes(),
            }) {
                Ok(tpl) => protowire::GetBlockTemplateResponseMessage {
                    block: Some(block_to_proto(&tpl.block, None, None)),
                    is_synced: tpl.is_synced,
                    error: None,
                },
                Err(e) => protowire::GetBlockTemplateResponseMessage {
                    block: None,
                    is_synced: false,
                    error: Some(rpc_error_to_proto(&e)),
                },
            };
            Some(Payload::GetBlockTemplateResponse(resp))
        }
        Payload::SubmitBlockRequest(r) => {
            let resp = match r.block {
                Some(ref proto_blk) => match proto_to_block(proto_blk) {
                    Ok(block) => match service.submit_block(SubmitBlockRequest {
                        block,
                        allow_non_daa_blocks: r.allow_non_daa_blocks,
                    }) {
                        Ok(res) if res.accepted => protowire::SubmitBlockResponseMessage {
                            reject_reason: RejectReason::None as i32,
                            error: None,
                        },
                        Ok(_) => protowire::SubmitBlockResponseMessage {
                            reject_reason: RejectReason::BlockInvalid as i32,
                            error: Some(protowire::RpcError {
                                message: "block rejected".into(),
                            }),
                        },
                        Err(e) => protowire::SubmitBlockResponseMessage {
                            reject_reason: RejectReason::BlockInvalid as i32,
                            error: Some(rpc_error_to_proto(&e)),
                        },
                    },
                    Err(e) => protowire::SubmitBlockResponseMessage {
                        reject_reason: RejectReason::BlockInvalid as i32,
                        error: Some(protowire::RpcError {
                            message: e.to_string(),
                        }),
                    },
                },
                None => protowire::SubmitBlockResponseMessage {
                    reject_reason: RejectReason::BlockInvalid as i32,
                    error: Some(protowire::RpcError {
                        message: "missing block in SubmitBlockRequest".into(),
                    }),
                },
            };
            Some(Payload::SubmitBlockResponse(resp))
        }
        Payload::GetBlockRequest(r) => {
            let resp = match parse_hash(&r.hash, "hash") {
                Ok(hash) => match service.get_block(GetBlockRequest {
                    hash,
                    include_transactions: r.include_transactions,
                }) {
                    Ok(res) => protowire::GetBlockResponseMessage {
                        block: res
                            .block
                            .as_ref()
                            .map(|b| block_to_proto(b, res.verbose_data.as_ref(), None)),
                        error: None,
                    },
                    Err(e) => protowire::GetBlockResponseMessage {
                        block: None,
                        error: Some(rpc_error_to_proto(&e)),
                    },
                },
                Err(e) => protowire::GetBlockResponseMessage {
                    block: None,
                    error: Some(protowire::RpcError {
                        message: e.to_string(),
                    }),
                },
            };
            Some(Payload::GetBlockResponse(resp))
        }
        Payload::GetBlocksRequest(r) => {
            let low_hash = if r.low_hash.is_empty() {
                Ok(None)
            } else {
                parse_hash(&r.low_hash, "lowHash").map(Some)
            };
            let resp = match low_hash {
                Ok(low) => match service.get_blocks(GetBlocksRequest {
                    low_hash: low,
                    include_blocks: r.include_blocks,
                    include_transactions: r.include_transactions,
                }) {
                    Ok(res) => protowire::GetBlocksResponseMessage {
                        block_hashes: res.block_hashes.iter().map(ToString::to_string).collect(),
                        blocks: res
                            .blocks
                            .iter()
                            .filter_map(|b| {
                                b.block
                                    .as_ref()
                                    .map(|blk| block_to_proto(blk, b.verbose_data.as_ref(), None))
                            })
                            .collect(),
                        error: None,
                    },
                    Err(e) => protowire::GetBlocksResponseMessage {
                        error: Some(rpc_error_to_proto(&e)),
                        ..Default::default()
                    },
                },
                Err(e) => protowire::GetBlocksResponseMessage {
                    error: Some(protowire::RpcError {
                        message: e.to_string(),
                    }),
                    ..Default::default()
                },
            };
            Some(Payload::GetBlocksResponse(resp))
        }
        Payload::GetBlockCountRequest(_) => {
            let resp = match service.get_block_dag_info() {
                Ok(dag) => protowire::GetBlockCountResponseMessage {
                    block_count: dag.block_count,
                    header_count: dag.header_count,
                    error: None,
                },
                Err(e) => protowire::GetBlockCountResponseMessage {
                    error: Some(rpc_error_to_proto(&e)),
                    ..Default::default()
                },
            };
            Some(Payload::GetBlockCountResponse(resp))
        }
        Payload::GetBlockDagInfoRequest(_) => {
            let resp = match service.get_block_dag_info() {
                Ok(dag) => protowire::GetBlockDagInfoResponseMessage {
                    network_name: dag.network_name,
                    block_count: dag.block_count,
                    header_count: dag.header_count,
                    tip_hashes: dag.tip_hashes.iter().map(ToString::to_string).collect(),
                    difficulty: dag.difficulty,
                    past_median_time: dag.past_median_time as i64,
                    virtual_parent_hashes: dag
                        .virtual_parent_hashes
                        .iter()
                        .map(ToString::to_string)
                        .collect(),
                    pruning_point_hash: dag.pruning_point_hash.to_string(),
                    virtual_daa_score: dag.virtual_daa_score,
                    sink: dag.sink.to_string(),
                    error: None,
                },
                Err(e) => protowire::GetBlockDagInfoResponseMessage {
                    error: Some(rpc_error_to_proto(&e)),
                    ..Default::default()
                },
            };
            Some(Payload::GetBlockDagInfoResponse(resp))
        }
        Payload::GetSelectedTipHashRequest(_) => {
            let resp = match service.get_block_dag_info() {
                Ok(dag) => protowire::GetSelectedTipHashResponseMessage {
                    selected_tip_hash: dag.sink.to_string(),
                    error: None,
                },
                Err(e) => protowire::GetSelectedTipHashResponseMessage {
                    selected_tip_hash: String::new(),
                    error: Some(rpc_error_to_proto(&e)),
                },
            };
            Some(Payload::GetSelectedTipHashResponse(resp))
        }
        Payload::GetVirtualSelectedParentBlueScoreRequest(_) => {
            let resp = match service.get_block_dag_info() {
                Ok(dag) => {
                    let blue_score = service
                        .get_block(GetBlockRequest {
                            hash: dag.sink,
                            include_transactions: false,
                        })
                        .ok()
                        .and_then(|r| r.block)
                        .map(|b| b.header.blue_score)
                        .unwrap_or_else(|| dag.block_count.saturating_sub(1));
                    protowire::GetVirtualSelectedParentBlueScoreResponseMessage {
                        blue_score,
                        error: None,
                    }
                }
                Err(e) => protowire::GetVirtualSelectedParentBlueScoreResponseMessage {
                    blue_score: 0,
                    error: Some(rpc_error_to_proto(&e)),
                },
            };
            Some(Payload::GetVirtualSelectedParentBlueScoreResponse(resp))
        }
        Payload::GetConnectedPeerInfoRequest(_) => {
            let resp = match service.get_peer_info() {
                Ok(res) => protowire::GetConnectedPeerInfoResponseMessage {
                    infos: res.peers.iter().map(peer_info_to_proto).collect(),
                    error: None,
                },
                Err(e) => protowire::GetConnectedPeerInfoResponseMessage {
                    infos: Vec::new(),
                    error: Some(rpc_error_to_proto(&e)),
                },
            };
            Some(Payload::GetConnectedPeerInfoResponse(resp))
        }
        Payload::GetMempoolEntriesRequest(r) => {
            let resp = match service.get_mempool_entries(GetMempoolEntriesRequest {
                include_orphan_pool: r.include_orphan_pool,
                filter_transaction_pool: r.filter_transaction_pool,
            }) {
                Ok(res) => protowire::GetMempoolEntriesResponseMessage {
                    entries: res.entries.iter().map(mempool_entry_to_proto).collect(),
                    error: None,
                },
                Err(e) => protowire::GetMempoolEntriesResponseMessage {
                    entries: Vec::new(),
                    error: Some(rpc_error_to_proto(&e)),
                },
            };
            Some(Payload::GetMempoolEntriesResponse(resp))
        }
        Payload::GetMempoolEntryRequest(r) => {
            let resp = match parse_hash(&r.tx_id, "txId") {
                Ok(tx_id) => match service.get_mempool_entries(GetMempoolEntriesRequest {
                    include_orphan_pool: r.include_orphan_pool,
                    filter_transaction_pool: r.filter_transaction_pool,
                }) {
                    Ok(res) => {
                        if let Some(entry) =
                            res.entries.iter().find(|e| e.transaction_id == tx_id)
                        {
                            protowire::GetMempoolEntryResponseMessage {
                                entry: Some(mempool_entry_to_proto(entry)),
                                error: None,
                            }
                        } else {
                            protowire::GetMempoolEntryResponseMessage {
                                entry: None,
                                error: Some(rpc_error_to_proto(&RpcError::NotFound(format!(
                                    "transaction {tx_id} not in mempool"
                                )))),
                            }
                        }
                    }
                    Err(e) => protowire::GetMempoolEntryResponseMessage {
                        entry: None,
                        error: Some(rpc_error_to_proto(&e)),
                    },
                },
                Err(e) => protowire::GetMempoolEntryResponseMessage {
                    entry: None,
                    error: Some(protowire::RpcError {
                        message: e.to_string(),
                    }),
                },
            };
            Some(Payload::GetMempoolEntryResponse(resp))
        }
        Payload::GetUtxosByAddressesRequest(r) => {
            let resp = match service.get_utxos_by_addresses(GetUtxosByAddressesRequest {
                addresses: r.addresses,
            }) {
                Ok(res) => protowire::GetUtxosByAddressesResponseMessage {
                    entries: utxos_to_proto(&res.entries),
                    error: None,
                },
                Err(e) => protowire::GetUtxosByAddressesResponseMessage {
                    entries: Vec::new(),
                    error: Some(rpc_error_to_proto(&e)),
                },
            };
            Some(Payload::GetUtxosByAddressesResponse(resp))
        }
        Payload::GetBalanceByAddressRequest(r) => {
            let resp = match service.get_balances_by_addresses(GetBalancesByAddressesRequest {
                addresses: vec![r.address],
            }) {
                Ok(res) => protowire::GetBalanceByAddressResponseMessage {
                    balance: res.entries.first().map(|e| e.balance).unwrap_or(0),
                    error: None,
                },
                Err(e) => protowire::GetBalanceByAddressResponseMessage {
                    balance: 0,
                    error: Some(rpc_error_to_proto(&e)),
                },
            };
            Some(Payload::GetBalanceByAddressResponse(resp))
        }
        Payload::GetBalancesByAddressesRequest(r) => {
            let resp = match service.get_balances_by_addresses(GetBalancesByAddressesRequest {
                addresses: r.addresses,
            }) {
                Ok(res) => protowire::GetBalancesByAddressesResponseMessage {
                    entries: res
                        .entries
                        .into_iter()
                        .map(|e| protowire::RpcBalancesByAddressesEntry {
                            address: e.address,
                            balance: e.balance,
                            error: None,
                        })
                        .collect(),
                    error: None,
                },
                Err(e) => protowire::GetBalancesByAddressesResponseMessage {
                    entries: Vec::new(),
                    error: Some(rpc_error_to_proto(&e)),
                },
            };
            Some(Payload::GetBalancesByAddressesResponse(resp))
        }
        Payload::SubmitTransactionRequest(r) => {
            let resp = match r.transaction {
                Some(ref proto_tx) => match proto_to_tx(proto_tx) {
                    Ok(tx) => match service.submit_transaction(SubmitTransactionRequest {
                        transaction: tx,
                        allow_orphan: r.allow_orphan,
                    }) {
                        Ok(res) => protowire::SubmitTransactionResponseMessage {
                            transaction_id: res.transaction_id.to_string(),
                            error: None,
                        },
                        Err(e) => protowire::SubmitTransactionResponseMessage {
                            transaction_id: String::new(),
                            error: Some(rpc_error_to_proto(&e)),
                        },
                    },
                    Err(e) => protowire::SubmitTransactionResponseMessage {
                        transaction_id: String::new(),
                        error: Some(protowire::RpcError {
                            message: e.to_string(),
                        }),
                    },
                },
                None => protowire::SubmitTransactionResponseMessage {
                    transaction_id: String::new(),
                    error: Some(protowire::RpcError {
                        message: "missing transaction in SubmitTransactionRequest".into(),
                    }),
                },
            };
            Some(Payload::SubmitTransactionResponse(resp))
        }
        Payload::GetCoinSupplyRequest(_) => {
            let resp = match service.get_coin_supply() {
                Ok(res) => protowire::GetCoinSupplyResponseMessage {
                    max_sompi: res.max_sompi,
                    circulating_sompi: res.circulating_sompi,
                    error: None,
                },
                Err(e) => protowire::GetCoinSupplyResponseMessage {
                    error: Some(rpc_error_to_proto(&e)),
                    ..Default::default()
                },
            };
            Some(Payload::GetCoinSupplyResponse(resp))
        }
        Payload::EstimateNetworkHashesPerSecondRequest(r) => {
            let start_hash = if r.start_hash.is_empty() {
                Ok(None)
            } else {
                parse_hash(&r.start_hash, "startHash").map(Some)
            };
            let resp = match start_hash {
                Ok(start_hash) => match service.estimate_network_hashes_per_second(
                    EstimateNetworkHashesPerSecondRequest {
                        window_size: r.window_size,
                        start_hash,
                    },
                ) {
                    Ok(res) => protowire::EstimateNetworkHashesPerSecondResponseMessage {
                        network_hashes_per_second: res.network_hashes_per_second,
                        error: None,
                    },
                    Err(e) => protowire::EstimateNetworkHashesPerSecondResponseMessage {
                        network_hashes_per_second: 0,
                        error: Some(rpc_error_to_proto(&e)),
                    },
                },
                Err(e) => protowire::EstimateNetworkHashesPerSecondResponseMessage {
                    network_hashes_per_second: 0,
                    error: Some(protowire::RpcError {
                        message: e.to_string(),
                    }),
                },
            };
            Some(Payload::EstimateNetworkHashesPerSecondResponse(resp))
        }
        Payload::GetFeeEstimateRequest(_) => {
            let resp = match service.get_fee_estimate() {
                Ok(res) => protowire::GetFeeEstimateResponseMessage {
                    estimate: Some(fee_estimate_to_proto(&res.estimate)),
                    error: None,
                },
                Err(e) => protowire::GetFeeEstimateResponseMessage {
                    estimate: None,
                    error: Some(rpc_error_to_proto(&e)),
                },
            };
            Some(Payload::GetFeeEstimateResponse(resp))
        }
        _ => None,
    }
}
