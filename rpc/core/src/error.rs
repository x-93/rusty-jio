use thiserror::Error;

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum RpcError {
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("consensus error: {0}")]
    Consensus(String),
    #[error("mempool error: {0}")]
    Mempool(String),
    #[error("mining error: {0}")]
    Mining(String),
    #[error("internal RPC error: {0}")]
    Internal(String),
}

pub type RpcResult<T> = Result<T, RpcError>;
