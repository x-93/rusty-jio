//! End-to-end integration tests across `daemon`, `rpc` (gRPC + wRPC), `wallet`, and `simpa`.

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::thread;

    use jio_addresses::{Address, Prefix};
    use jio_daemon::{JiopadNode, NodeConfig};
    use jio_grpc_client::GrpcClient;
    use jio_grpc_server::GrpcServer;
    use jio_notify::scope::Scope;
    use jio_rothschild::generate_signed_batch;
    use jio_rpc_core::RpcApi;
    use jio_rpc_core::model::{GetMempoolEntriesRequest, SubmitTransactionRequest};
    use jio_simpa::run_simulation;
    use jio_wrpc_client::WrpcClient;
    use jio_wrpc_server::{WrpcEncoding, WrpcServer};

    #[test]
    fn daemon_mines_and_serves_grpc_and_wrpc_and_mempool_txs() {
        let node = JiopadNode::new_in_memory(NodeConfig::default()).unwrap();
        let (_sub_id, rx) = node.notifier.subscribe(Scope::BlockAdded, 16);

        let miner_addr =
            Address::from_pq_pubkey(Prefix::Testnet, 0x02, b"integration-miner").encode();
        let mined_hash = node
            .mine_one_block(&miner_addr, 5_000_000)
            .unwrap()
            .expect("mined");
        assert!(rx.try_recv().is_ok());

        // Submit a hybrid-signed transaction from rothschild via gRPC.
        let (tx, _mass) = generate_signed_batch(1)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        let rpc: Arc<dyn RpcApi> = Arc::clone(&node.rpc) as Arc<dyn RpcApi>;

        let grpc_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let grpc_addr = grpc_listener.local_addr().unwrap();
        let grpc_server = GrpcServer::new(Arc::clone(&rpc));
        let grpc_thread = thread::spawn(move || {
            for _ in 0..2 {
                let (mut stream, _) = grpc_listener.accept().unwrap();
                grpc_server.serve_one(&mut stream).unwrap();
            }
        });

        let grpc_client = GrpcClient::new(grpc_addr);
        let sub_err = grpc_client
            .submit_transaction(SubmitTransactionRequest {
                transaction: tx,
                allow_orphan: false,
            })
            .expect_err("unbacked transaction must be rejected by mempool UTXO validation");
        assert!(sub_err.to_string().contains("missing UTXO outpoint"));
        let dag_info = grpc_client.get_block_dag_info().unwrap();
        assert_eq!(dag_info.tip_hashes, vec![mined_hash]);
        grpc_thread.join().unwrap();

        // Query mempool over wRPC JSON and verify rejected transaction did not enter mempool.
        let wrpc_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let wrpc_addr = wrpc_listener.local_addr().unwrap();
        let wrpc_server = WrpcServer::new(rpc, WrpcEncoding::Json);
        let wrpc_thread = thread::spawn(move || {
            let (mut stream, _) = wrpc_listener.accept().unwrap();
            wrpc_server.serve_one(&mut stream).unwrap();
        });
        let wrpc_client = WrpcClient::new(wrpc_addr, WrpcEncoding::Json);
        let mempool_entries = wrpc_client
            .get_mempool_entries(GetMempoolEntriesRequest::default())
            .unwrap();
        assert!(mempool_entries.entries.is_empty());
        wrpc_thread.join().unwrap();
    }

    #[test]
    fn simpa_integration_produces_non_empty_dag() {
        let hashes = run_simulation(2).unwrap();
        assert_eq!(hashes.len(), 2);
        assert_ne!(hashes[0], hashes[1]);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn protowire_grpc_message_stream_supports_miner_flow_and_notifications() {
        use jio_grpc_core::protowire::{
            self, JiopadMessage, RpcNotifyCommand, jiopad_message::Payload,
            rpc_client::RpcClient, rpc_server::RpcServer,
        };
        use jio_grpc_server::protowire_server::ProtowireGrpcService;
        use tokio::sync::mpsc;
        use tokio_stream::StreamExt;
        use tokio_stream::wrappers::{ReceiverStream, TcpListenerStream};

        let node = Arc::new(JiopadNode::new_in_memory(NodeConfig::default()).unwrap());
        let rpc: Arc<dyn RpcApi> = Arc::clone(&node.rpc) as Arc<dyn RpcApi>;
        let grpc_svc = ProtowireGrpcService::new(rpc, Some(Arc::clone(&node.notifier)));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let incoming = TcpListenerStream::new(listener);

        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        let server_task = tokio::spawn(async move {
            tonic::transport::Server::builder()
                .add_service(RpcServer::new(grpc_svc))
                .serve_with_incoming_shutdown(incoming, async {
                    let _ = shutdown_rx.await;
                })
                .await
                .unwrap();
        });

        let endpoint = format!("http://{addr}");
        let mut client = RpcClient::connect(endpoint).await.unwrap();
        let (tx, rx) = mpsc::channel::<JiopadMessage>(32);
        let mut stream = client
            .message_stream(ReceiverStream::new(rx))
            .await
            .unwrap()
            .into_inner();

        // 1. GetInfo
        tx.send(JiopadMessage {
            id: 1,
            payload: Some(Payload::GetInfoRequest(protowire::GetInfoRequestMessage {})),
        })
        .await
        .unwrap();
        let resp1 = stream.next().await.unwrap().unwrap();
        assert_eq!(resp1.id, 1);
        match resp1.payload.unwrap() {
            Payload::GetInfoResponse(info) => {
                assert!(info.error.is_none());
                assert!(info.has_notify_command);
                assert!(info.has_message_id);
                assert!(info.is_synced);
            }
            other => panic!("unexpected payload: {other:?}"),
        }

        // 2. GetBlockTemplate
        let pay_address = Address::from_pq_pubkey(Prefix::Testnet, 0x02, b"grpc-miner").encode();
        tx.send(JiopadMessage {
            id: 2,
            payload: Some(Payload::GetBlockTemplateRequest(
                protowire::GetBlockTemplateRequestMessage {
                    pay_address: pay_address.clone(),
                    extra_data: "jiominer".into(),
                },
            )),
        })
        .await
        .unwrap();
        let resp2 = stream.next().await.unwrap().unwrap();
        assert_eq!(resp2.id, 2);
        let template_block = match resp2.payload.unwrap() {
            Payload::GetBlockTemplateResponse(tpl) => {
                assert!(tpl.error.is_none());
                assert!(tpl.is_synced);
                tpl.block.expect("block")
            }
            other => panic!("unexpected payload: {other:?}"),
        };
        assert!(!template_block.transactions.is_empty());

        // 3. Subscribe to NotifyNewBlockTemplate
        tx.send(JiopadMessage {
            id: 3,
            payload: Some(Payload::NotifyNewBlockTemplateRequest(
                protowire::NotifyNewBlockTemplateRequestMessage {
                    command: RpcNotifyCommand::NotifyStart as i32,
                },
            )),
        })
        .await
        .unwrap();
        let resp3 = stream.next().await.unwrap().unwrap();
        assert_eq!(resp3.id, 3);
        assert!(matches!(
            resp3.payload.unwrap(),
            Payload::NotifyNewBlockTemplateResponse(r) if r.error.is_none()
        ));

        // 4. Mine a block via node (triggers NewBlockTemplateNotification on stream)
        let _mined = node
            .mine_one_block(&pay_address, 5_000_000)
            .unwrap()
            .expect("mined");

        let notif = tokio::time::timeout(std::time::Duration::from_secs(2), stream.next())
            .await
            .expect("notification timeout")
            .unwrap()
            .unwrap();
        assert!(matches!(
            notif.payload.unwrap(),
            Payload::NewBlockTemplateNotification(_)
        ));

        // 5. GetBlockDagInfo + GetVirtualSelectedParentBlueScore
        tx.send(JiopadMessage {
            id: 4,
            payload: Some(Payload::GetBlockDagInfoRequest(
                protowire::GetBlockDagInfoRequestMessage {},
            )),
        })
        .await
        .unwrap();
        let resp4 = stream.next().await.unwrap().unwrap();
        assert_eq!(resp4.id, 4);
        match resp4.payload.unwrap() {
            Payload::GetBlockDagInfoResponse(dag) => {
                assert!(dag.error.is_none());
                assert!(dag.block_count >= 2);
                assert!(!dag.virtual_parent_hashes.is_empty());
            }
            other => panic!("unexpected payload: {other:?}"),
        }

        drop(tx);
        let _ = shutdown_tx.send(());
        let _ = server_task.await;
    }
}
