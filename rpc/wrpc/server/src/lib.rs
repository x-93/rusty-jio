//! wRPC server supporting Borsh and JSON encodings over framed streams.

use std::io::{Read, Write};
use std::sync::Arc;

use jio_rpc_core::RpcApi;
use jio_rpc_core::model::{GetMempoolEntriesRequest, RpcRequest, RpcResponse};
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
            WrpcEncoding::Json => {
                match serde_json::from_slice::<RpcRequest>(payload) {
                    Ok(req) => req,
                    Err(e) => {
                        let trimmed = payload.trim_ascii();
                        if trimmed == b"\"GetMempoolEntries\"" {
                            RpcRequest::GetMempoolEntries(GetMempoolEntriesRequest::default())
                        } else {
                            return Err(WrpcServerError::Codec(e.to_string()));
                        }
                    }
                }
            }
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
        let req_buf = read_wrpc_frame(stream)?;
        self.write_response_for_frame(stream, &req_buf)
    }

    /// Serves multiple framed requests on a persistent connection until EOF or idle timeout.
    pub fn serve_connection<S: Read + Write, F: FnMut()>(
        &self,
        stream: &mut S,
        mut on_request: F,
    ) -> Result<(), WrpcServerError> {
        loop {
            let req_buf = match read_wrpc_frame(stream) {
                Ok(buf) => buf,
                Err(WrpcServerError::Io(ref err))
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::UnexpectedEof
                            | std::io::ErrorKind::WouldBlock
                            | std::io::ErrorKind::TimedOut
                            | std::io::ErrorKind::ConnectionReset
                    ) =>
                {
                    return Ok(());
                }
                Err(err) => return Err(err),
            };
            self.write_response_for_frame(stream, &req_buf)?;
            on_request();
        }
    }

    fn write_response_for_frame<S: Read + Write>(
        &self,
        stream: &mut S,
        req_buf: &[u8],
    ) -> Result<(), WrpcServerError> {
        let resp_buf = self.handle_bytes(req_buf)?;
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

const INITIAL_FRAME_CAP: usize = 64 * 1024;

fn read_wrpc_frame<R: Read>(reader: &mut R) -> Result<Vec<u8>, WrpcServerError> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf)?;
    let len = u32::from_le_bytes(len_buf) as usize;
    if len > MAX_WRPC_FRAME_BYTES {
        return Err(WrpcServerError::FrameTooLarge(len));
    }
    let mut req_buf = Vec::with_capacity(len.min(INITIAL_FRAME_CAP));
    let read = reader.by_ref().take(len as u64).read_to_end(&mut req_buf)?;
    if read != len {
        return Err(WrpcServerError::Io(std::io::Error::from(
            std::io::ErrorKind::UnexpectedEof,
        )));
    }
    Ok(req_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::net::TcpListener;
    use std::thread;

    use jio_rpc_core::model::*;
    use jio_rpc_core::{RpcApi, RpcError, RpcResult};

    struct StubRpc;
    impl RpcApi for StubRpc {
        fn ping(&self) -> RpcResult<PingResponse> {
            Ok(PingResponse { pong: true })
        }
        fn get_info(&self) -> RpcResult<GetInfoResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_block_dag_info(&self) -> RpcResult<GetBlockDagInfoResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_block(&self, _: GetBlockRequest) -> RpcResult<GetBlockResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_blocks(&self, _: GetBlocksRequest) -> RpcResult<GetBlocksResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn submit_block(&self, _: SubmitBlockRequest) -> RpcResult<SubmitBlockResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_block_template(&self, _: GetBlockTemplateRequest) -> RpcResult<GetBlockTemplateResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn submit_transaction(&self, _: SubmitTransactionRequest) -> RpcResult<SubmitTransactionResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_transaction(&self, _: GetTransactionRequest) -> RpcResult<GetTransactionResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_balances_by_addresses(&self, _: GetBalancesByAddressesRequest) -> RpcResult<GetBalancesByAddressesResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_utxos_by_addresses(&self, _: GetUtxosByAddressesRequest) -> RpcResult<GetUtxosByAddressesResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_coin_supply(&self) -> RpcResult<GetCoinSupplyResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_block_reward(&self) -> RpcResult<GetBlockRewardResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_halving(&self) -> RpcResult<GetHalvingResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_fee_estimate(&self) -> RpcResult<GetFeeEstimateResponse> {
            Ok(GetFeeEstimateResponse {
                estimate: RpcFeeEstimate {
                    priority_bucket: RpcFeerateBucket {
                        feerate: 10,
                        estimated_seconds: 1,
                    },
                    normal_buckets: vec![],
                    low_buckets: vec![],
                },
            })
        }
        fn estimate_network_hashes_per_second(&self, _: EstimateNetworkHashesPerSecondRequest) -> RpcResult<EstimateNetworkHashesPerSecondResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_transactions_by_addresses(&self, _: GetTransactionsByAddressesRequest) -> RpcResult<GetTransactionsByAddressesResponse> {
            Err(RpcError::NotFound("stub".into()))
        }
        fn get_mempool_entries(&self, _: GetMempoolEntriesRequest) -> RpcResult<GetMempoolEntriesResponse> {
            Ok(GetMempoolEntriesResponse { entries: vec![] })
        }
        fn get_peer_info(&self) -> RpcResult<GetPeerInfoResponse> {
            Ok(GetPeerInfoResponse { peers: vec![] })
        }
    }

    #[test]
    fn read_wrpc_frame_rejects_truncated_max_length_header() {
        let len = (MAX_WRPC_FRAME_BYTES as u32).to_le_bytes();
        let mut cursor = Cursor::new(len);
        let err = read_wrpc_frame(&mut cursor).unwrap_err();
        assert!(matches!(
            err,
            WrpcServerError::Io(ref io_err) if io_err.kind() == std::io::ErrorKind::UnexpectedEof
        ));
    }

    #[test]
    fn get_mempool_entries_accepts_unit_and_object_json_and_fee_estimate_uses_camel_case() {
        let srv = WrpcServer::new(Arc::new(StubRpc), WrpcEncoding::Json);

        let unit_resp = srv.handle_bytes(br#""GetMempoolEntries""#).unwrap();
        assert!(std::str::from_utf8(&unit_resp).unwrap().contains("entries"));

        let obj_resp = srv
            .handle_bytes(
                br#"{"GetMempoolEntries":{"include_orphan_pool":true,"filter_transaction_pool":false}}"#,
            )
            .unwrap();
        assert!(std::str::from_utf8(&obj_resp).unwrap().contains("entries"));

        let fee_resp = srv.handle_bytes(br#""GetFeeEstimate""#).unwrap();
        let fee_json = std::str::from_utf8(&fee_resp).unwrap();
        assert!(fee_json.contains("priorityBucket"));
        assert!(fee_json.contains("estimatedSeconds"));
    }

    #[test]
    fn wrpc_serve_connection_handles_multiple_requests_on_single_socket() {
        let srv = WrpcServer::new(Arc::new(StubRpc), WrpcEncoding::Json);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut count = 0usize;
            srv.serve_connection(&mut stream, || count += 1).unwrap();
            assert_eq!(count, 2);
        });

        let mut client = std::net::TcpStream::connect(addr).unwrap();
        for req in [br#""Ping""#.as_slice(), br#""GetFeeEstimate""#.as_slice()] {
            let len = (req.len() as u32).to_le_bytes();
            client.write_all(&len).unwrap();
            client.write_all(req).unwrap();
            client.flush().unwrap();

            let mut resp_len_buf = [0u8; 4];
            client.read_exact(&mut resp_len_buf).unwrap();
            let resp_len = u32::from_le_bytes(resp_len_buf) as usize;
            let mut resp_buf = vec![0u8; resp_len];
            client.read_exact(&mut resp_buf).unwrap();
        }
        drop(client);
        handle.join().unwrap();
    }
}
