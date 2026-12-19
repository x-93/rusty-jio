//! Consensus database store modules and Borsh codec helpers.

pub mod acceptance_data;
pub mod block_transactions;
pub mod block_window_cache;
pub mod children;
pub mod daa;
pub mod depth;
pub mod ghostdag;
pub mod headers;
pub mod headers_selected_tip;
pub mod past_pruning_points;
pub mod pruning;
pub mod pruning_utxoset;
pub mod reachability;
pub mod relations;
pub mod selected_chain;
pub mod statuses;
pub mod tips;
pub mod utxo_diffs;
pub mod utxo_multisets;
pub mod utxo_set;
pub mod virtual_state;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_database::errors::DbError;

/// Serializes `value` with Borsh, mapping encoding errors into [`DbError::Backend`].
pub(crate) fn encode_borsh<T: BorshSerialize>(value: &T) -> Result<Vec<u8>, DbError> {
    borsh::to_vec(value).map_err(|err| DbError::Backend(err.to_string()))
}

/// Deserializes `bytes` with Borsh, mapping decoding errors into [`DbError::Backend`].
pub(crate) fn decode_borsh<T: BorshDeserialize>(bytes: &[u8]) -> Result<T, DbError> {
    T::try_from_slice(bytes).map_err(|err| DbError::Backend(err.to_string()))
}
