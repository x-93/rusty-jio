use crate::block_template::errors::BlockTemplateError;
use crate::mempool::errors::MempoolError;
use thiserror::Error;

#[derive(Debug, Error, Clone)]
pub enum MiningError {
    #[error("Mempool error: {0}")]
    Mempool(#[from] MempoolError),

    #[error("Block template error: {0}")]
    BlockTemplate(#[from] BlockTemplateError),

    #[error("Consensus pipeline error: {0}")]
    Consensus(String),
}

pub type MiningResult<T> = Result<T, MiningError>;
