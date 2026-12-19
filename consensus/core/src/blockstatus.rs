//! Consensus block validation status enum and state predicates.

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

/// Lifecycle status of a block tracked by consensus.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
pub enum BlockStatus {
    /// Invalid block rejected by consensus rules.
    StatusInvalid,
    /// Valid block with full UTXO verification completed.
    StatusUTXOValid,
    /// Block awaiting full UTXO verification.
    StatusUTXOPendingVerification,
    /// Header validated without body.
    StatusHeaderOnly,
    /// Disqualified from chain selection (e.g. mergeset/finality violation).
    StatusDisqualifiedFromChain,
}

impl BlockStatus {
    /// Returns `true` if the block is valid or pending UTXO verification (eligible for DAG inclusion).
    pub const fn is_utxo_valid_or_pending(self) -> bool {
        matches!(
            self,
            Self::StatusUTXOValid | Self::StatusUTXOPendingVerification
        )
    }

    /// Returns `true` if the block has been permanently marked invalid.
    pub const fn is_invalid(self) -> bool {
        matches!(self, Self::StatusInvalid)
    }

    /// Returns `true` if a block body has been received and stored (even if invalid/disqualified).
    pub const fn has_block_body(self) -> bool {
        matches!(
            self,
            Self::StatusUTXOValid
                | Self::StatusUTXOPendingVerification
                | Self::StatusDisqualifiedFromChain
        )
    }

    /// Returns `true` if only the header has been processed so far.
    pub const fn is_header_only(self) -> bool {
        matches!(self, Self::StatusHeaderOnly)
    }

    /// Returns `true` if a valid header is present in consensus storage.
    pub const fn has_block_header(self) -> bool {
        !matches!(self, Self::StatusInvalid)
    }
}
