//! wRPC-to-gRPC bridge forwarding wRPC requests to an upstream gRPC node.

use std::net::SocketAddr;
use std::sync::Arc;

use jio_grpc_client::GrpcClient;
use jio_rpc_core::RpcApi;
use jio_wrpc_server::{WrpcEncoding, WrpcServer};

/// Creates a [`WrpcServer`] backed by a [`GrpcClient`] pointing to `grpc_addr`.
pub fn build_wrpc_proxy(grpc_addr: SocketAddr, encoding: WrpcEncoding) -> WrpcServer {
    let client: Arc<dyn RpcApi> = Arc::new(GrpcClient::new(grpc_addr));
    WrpcServer::new(client, encoding)
}
