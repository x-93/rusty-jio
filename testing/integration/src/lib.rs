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
    use jio_rpc_core::model::SubmitTransactionRequest;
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
        let mempool_entries = wrpc_client.get_mempool_entries().unwrap();
        assert!(mempool_entries.entries.is_empty());
        wrpc_thread.join().unwrap();
    }

    #[test]
    fn simpa_integration_produces_non_empty_dag() {
        let hashes = run_simulation(2).unwrap();
        assert_eq!(hashes.len(), 2);
        assert_ne!(hashes[0], hashes[1]);
    }
}
