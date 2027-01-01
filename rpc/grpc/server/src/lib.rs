//! gRPC server implementations:
//! - [`protowire_server::ProtowireGrpcService`]: real Kaspa-compatible HTTP/2 `protowire.RPC/MessageStream` server.
//! - [`GrpcServer`]: legacy 4-byte length-prefixed Borsh framed server.

pub mod protowire_server;

use std::io::{Read, Write};
use std::sync::Arc;

use jio_grpc_core::{
    GrpcError, decode_request, encode_response, read_grpc_frame, write_grpc_frame,
};
use jio_rpc_core::RpcApi;
use jio_rpc_macros::dispatch_rpc_request;

/// gRPC request handler backed by an [`RpcApi`] service.
pub struct GrpcServer {
    service: Arc<dyn RpcApi>,
}

impl GrpcServer {
    pub fn new(service: Arc<dyn RpcApi>) -> Self {
        Self { service }
    }

    pub fn handle_bytes(&self, payload: &[u8]) -> Result<Vec<u8>, GrpcError> {
        let req = decode_request(payload)?;
        let resp = dispatch_rpc_request!(&*self.service, req);
        encode_response(&resp)
    }

    pub fn serve_one<S: Read + Write>(&self, stream: &mut S) -> Result<(), GrpcError> {
        let req_bytes = read_grpc_frame(stream)?;
        let resp_bytes = self.handle_bytes(&req_bytes)?;
        write_grpc_frame(stream, &resp_bytes)
    }
}
