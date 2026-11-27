use thiserror::Error;

#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum CoinbaseError {
    #[error("Coinbase payload script public key length {0} exceeds max allowed {1}")]
    PayloadScriptPublicKeyLenAboveMax(usize, u8),

    #[error("Coinbase payload length {0} is below min allowed {1}")]
    PayloadLenBelowMin(usize, usize),

    #[error("Coinbase payload length {0} exceeds max allowed {1}")]
    PayloadLenAboveMax(usize, usize),

    #[error("Coinbase payload length {0} cannot contain script public key requiring length {1}")]
    PayloadCantContainScriptPublicKey(usize, usize),

    #[error("Coinbase error: {0}")]
    Custom(String),
}

pub type CoinbaseResult<T> = Result<T, CoinbaseError>;
