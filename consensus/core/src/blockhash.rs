//! Block hash type alias, origin sentinel, and helpers.

pub use jio_hashes::Hash as BlockHash;
use jio_hashes::ZERO_HASH;

/// Shared immutable vector of block hashes.
pub type BlockHashes = std::sync::Arc<Vec<BlockHash>>;

/// Sentinel origin hash (`ZERO_HASH`) representing the virtual/pre-genesis root.
pub const ORIGIN: BlockHash = ZERO_HASH;

/// Consensus extensions on [`BlockHash`].
pub trait BlockHashExtensions {
    /// Returns `true` if this hash equals the [`ORIGIN`] sentinel.
    fn is_origin(&self) -> bool;
}

impl BlockHashExtensions for BlockHash {
    fn is_origin(&self) -> bool {
        *self == ORIGIN
    }
}
