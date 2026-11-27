use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum BlockTemplateError {
    #[error("Failed to query consensus for virtual state: {0}")]
    ConsensusError(String),

    #[error("Coinbase transaction build error: {0}")]
    CoinbaseBuildError(String),

    #[error("Block mass exceeds maximum limit: current {0}, max {1}")]
    ExceedsMaxMass(u64, u64),

    #[error("Internal block template error: {0}")]
    Internal(String),
}

pub type BlockTemplateResult<T> = Result<T, BlockTemplateError>;
