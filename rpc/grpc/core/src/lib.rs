//! gRPC wire framing, `protowire` protobuf definitions, and request/response codecs over [`jio_rpc_core`].

pub mod protowire {
    tonic::include_proto!("protowire");
}

pub mod convert;

use std::io::{Read, Write};

use jio_rpc_core::model::{RpcRequest, RpcResponse};
use thiserror::Error;

pub const MAX_GRPC_FRAME_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum GrpcError {
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("codec error: {0}")]
    Codec(String),
    #[error("frame size {0} exceeds {MAX_GRPC_FRAME_BYTES}")]
    FrameTooLarge(usize),
    #[error("remote RPC error: {0}")]
    Remote(String),
}

pub fn encode_request(req: &RpcRequest) -> Result<Vec<u8>, GrpcError> {
    borsh::to_vec(req).map_err(|e| GrpcError::Codec(e.to_string()))
}

pub fn decode_request(bytes: &[u8]) -> Result<RpcRequest, GrpcError> {
    borsh::from_slice(bytes).map_err(|e| GrpcError::Codec(e.to_string()))
}

pub fn encode_response(resp: &RpcResponse) -> Result<Vec<u8>, GrpcError> {
    borsh::to_vec(resp).map_err(|e| GrpcError::Codec(e.to_string()))
}

pub fn decode_response(bytes: &[u8]) -> Result<RpcResponse, GrpcError> {
    borsh::from_slice(bytes).map_err(|e| GrpcError::Codec(e.to_string()))
}

pub fn write_grpc_frame<W: Write>(writer: &mut W, payload: &[u8]) -> Result<(), GrpcError> {
    if payload.len() > MAX_GRPC_FRAME_BYTES {
        return Err(GrpcError::FrameTooLarge(payload.len()));
    }
    let len = u32::try_from(payload.len()).map_err(|_| GrpcError::FrameTooLarge(payload.len()))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(payload)?;
    writer.flush()?;
    Ok(())
}

const INITIAL_FRAME_CAP: usize = 64 * 1024;

pub fn read_grpc_frame<R: Read>(reader: &mut R) -> Result<Vec<u8>, GrpcError> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_GRPC_FRAME_BYTES {
        return Err(GrpcError::FrameTooLarge(len));
    }
    let mut buf = Vec::with_capacity(len.min(INITIAL_FRAME_CAP));
    let read = reader.by_ref().take(len as u64).read_to_end(&mut buf)?;
    if read != len {
        return Err(GrpcError::Io(std::io::Error::from(
            std::io::ErrorKind::UnexpectedEof,
        )));
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn read_grpc_frame_rejects_truncated_max_length_header() {
        let len = (MAX_GRPC_FRAME_BYTES as u32).to_le_bytes();
        let mut cursor = Cursor::new(len);
        let err = read_grpc_frame(&mut cursor).unwrap_err();
        assert!(matches!(
            err,
            GrpcError::Io(ref io_err) if io_err.kind() == std::io::ErrorKind::UnexpectedEof
        ));
    }

    #[test]
    fn grpc_frame_round_trip() {
        let payload = b"hello-grpc";
        let mut wire = Vec::new();
        write_grpc_frame(&mut wire, payload).unwrap();
        let decoded = read_grpc_frame(&mut Cursor::new(wire)).unwrap();
        assert_eq!(decoded, payload);
    }
}
