use thiserror::Error;

#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum ClientError {
    #[error("consensus core error: {0}")]
    ConsensusCore(String),
    #[error("invalid hex string: {0}")]
    InvalidHex(String),
    #[error("signing error: {0}")]
    Signing(String),
}
