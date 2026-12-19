//! Top-level consensus core validation errors.

use std::fmt;

use crate::errors::block::BlockError;
use crate::errors::coinbase::CoinbaseError;
use crate::errors::config::ConfigError;
use crate::errors::difficulty::DifficultyError;
use crate::errors::pruning::PruningError;
use crate::errors::sync::SyncError;
use crate::errors::traversal::TraversalError;
use crate::errors::tx::TxError;
use crate::quhash::QuHashError;
use crate::utxo::utxo_error::UtxoError;

/// Consensus validation errors for core data structures and protocol rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConsensusCoreError {
    /// Block header version is unsupported.
    UnsupportedVersion(u16),
    /// Non-genesis block header has no parent hashes.
    MissingParents,
    /// Block header timestamp is zero.
    ZeroTimestamp,
    /// Cached header hash does not match the canonical hash of its fields.
    InvalidHeaderHash,
    /// Block body or structural rule error.
    Block(BlockError),
    /// Transaction validation error.
    Tx(TxError),
    /// Coinbase payload validation error.
    Coinbase(CoinbaseError),
    /// Consensus configuration parameter error.
    Config(ConfigError),
    /// Difficulty calculation or target error.
    Difficulty(DifficultyError),
    /// Pruning point or proof error.
    Pruning(PruningError),
    /// Sync state or snapshot error.
    Sync(SyncError),
    /// DAG traversal error.
    Traversal(TraversalError),
    /// UTXO lookup, composition, or double-spend error.
    Utxo(UtxoError),
    /// Post-quantum QuHash commitment error.
    QuHash(QuHashError),
}

impl fmt::Display for ConsensusCoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => write!(f, "unsupported header version: {v}"),
            Self::MissingParents => {
                f.write_str("non-genesis block must reference at least one parent")
            }
            Self::ZeroTimestamp => f.write_str("block timestamp must be non-zero"),
            Self::InvalidHeaderHash => {
                f.write_str("header cached hash does not match computed header hash")
            }
            Self::Block(err) => write!(f, "block rule error: {err}"),
            Self::Tx(err) => write!(f, "transaction rule error: {err}"),
            Self::Coinbase(err) => write!(f, "coinbase rule error: {err}"),
            Self::Config(err) => write!(f, "consensus config error: {err}"),
            Self::Difficulty(err) => write!(f, "difficulty error: {err}"),
            Self::Pruning(err) => write!(f, "pruning error: {err}"),
            Self::Sync(err) => write!(f, "sync error: {err}"),
            Self::Traversal(err) => write!(f, "DAG traversal error: {err}"),
            Self::Utxo(err) => write!(f, "UTXO error: {err}"),
            Self::QuHash(err) => write!(f, "QuHash commitment error: {err}"),
        }
    }
}

impl std::error::Error for ConsensusCoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Block(e) => Some(e),
            Self::Tx(e) => Some(e),
            Self::Coinbase(e) => Some(e),
            Self::Config(e) => Some(e),
            Self::Difficulty(e) => Some(e),
            Self::Pruning(e) => Some(e),
            Self::Sync(e) => Some(e),
            Self::Traversal(e) => Some(e),
            Self::Utxo(e) => Some(e),
            Self::QuHash(e) => Some(e),
            Self::UnsupportedVersion(_)
            | Self::MissingParents
            | Self::ZeroTimestamp
            | Self::InvalidHeaderHash => None,
        }
    }
}

impl From<BlockError> for ConsensusCoreError {
    fn from(value: BlockError) -> Self {
        Self::Block(value)
    }
}

impl From<TxError> for ConsensusCoreError {
    fn from(value: TxError) -> Self {
        Self::Tx(value)
    }
}

impl From<CoinbaseError> for ConsensusCoreError {
    fn from(value: CoinbaseError) -> Self {
        Self::Coinbase(value)
    }
}

impl From<ConfigError> for ConsensusCoreError {
    fn from(value: ConfigError) -> Self {
        Self::Config(value)
    }
}

impl From<DifficultyError> for ConsensusCoreError {
    fn from(value: DifficultyError) -> Self {
        Self::Difficulty(value)
    }
}

impl From<PruningError> for ConsensusCoreError {
    fn from(value: PruningError) -> Self {
        Self::Pruning(value)
    }
}

impl From<SyncError> for ConsensusCoreError {
    fn from(value: SyncError) -> Self {
        Self::Sync(value)
    }
}

impl From<TraversalError> for ConsensusCoreError {
    fn from(value: TraversalError) -> Self {
        Self::Traversal(value)
    }
}

impl From<UtxoError> for ConsensusCoreError {
    fn from(value: UtxoError) -> Self {
        Self::Utxo(value)
    }
}

impl From<QuHashError> for ConsensusCoreError {
    fn from(value: QuHashError) -> Self {
        Self::QuHash(value)
    }
}
