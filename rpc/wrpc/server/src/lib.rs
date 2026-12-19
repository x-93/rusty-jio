//! wRPC server supporting Borsh and JSON encodings over framed streams.

use std::io::{Read, Write};
use std::sync::Arc;

use jio_rpc_core::RpcApi;
use jio_rpc_core::model::{RpcRequest, RpcResponse};
use jio_rpc_macros::dispatch_rpc_request;
use thiserror::Error;

pub const MAX_WRPC_FRAME_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WrpcEncoding {
    Borsh,
    Json,
}

#[derive(Debug, Error)]
pub enum WrpcServerError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Codec(String),
    #[error("frame size {0} exceeds {MAX_WRPC_FRAME_BYTES}")]
    FrameTooLarge(usize),
}

pub struct WrpcServer {
    service: Arc<dyn RpcApi>,
    encoding: WrpcEncoding,
}

impl WrpcServer {
    pub fn new(service: Arc<dyn RpcApi>, encoding: WrpcEncoding) -> Self {
        Self { service, encoding }
    }

    pub fn handle_bytes(&self, payload: &[u8]) -> Result<Vec<u8>, WrpcServerError> {
        let req: RpcRequest = match self.encoding {
            WrpcEncoding::Borsh => {
                borsh::from_slice(payload).map_err(|e| WrpcServerError::Codec(e.to_string()))?
            }
            WrpcEncoding::Json => serde_json::from_slice(payload)
                .map_err(|e| WrpcServerError::Codec(e.to_string()))?,
        };
        let resp: RpcResponse = dispatch_rpc_request!(&*self.service, req);
        match self.encoding {
            WrpcEncoding::Borsh => {
                borsh::to_vec(&resp).map_err(|e| WrpcServerError::Codec(e.to_string()))
            }
            WrpcEncoding::Json => {
                serde_json::to_vec(&resp).map_err(|e| WrpcServerError::Codec(e.to_string()))
            }
        }
    }

    pub fn serve_one<S: Read + Write>(&self, stream: &mut S) -> Result<(), WrpcServerError> {
        let mut len_buf = [0u8; 4];
        stream.read_exact(&mut len_buf)?;
        let len = u32::from_le_bytes(len_buf) as usize;
        if len > MAX_WRPC_FRAME_BYTES {
            return Err(WrpcServerError::FrameTooLarge(len));
        }
        let mut req_buf = vec![0u8; len];
        stream.read_exact(&mut req_buf)?;
        let resp_buf = self.handle_bytes(&req_buf)?;
        if resp_buf.len() > MAX_WRPC_FRAME_BYTES {
            return Err(WrpcServerError::FrameTooLarge(resp_buf.len()));
        }
        let out_len = u32::try_from(resp_buf.len())
            .map_err(|_| WrpcServerError::FrameTooLarge(resp_buf.len()))?;
        stream.write_all(&out_len.to_le_bytes())?;
        stream.write_all(&resp_buf)?;
        stream.flush()?;
        Ok(())
    }
}
