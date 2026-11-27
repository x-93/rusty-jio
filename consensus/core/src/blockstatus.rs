// blockstatus.rs
//
// Block validation status in the BlockDAG.

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

#[derive(
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Debug,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
#[repr(u8)]
#[borsh(use_discriminant = true)]
pub enum BlockStatus {
    StatusInvalid = 0,
    StatusHeaderOnly = 1,
    StatusUTXOPendingVerification = 2,
    StatusUTXOValid = 3,
    StatusDisqualifiedFromChain = 4,
}

impl Default for BlockStatus {
    fn default() -> Self {
        Self::StatusInvalid
    }
}

impl BlockStatus {
    #[inline(always)]
    pub fn is_header_only(&self) -> bool {
        matches!(self, Self::StatusHeaderOnly)
    }

    #[inline(always)]
    pub fn has_block_header(&self) -> bool {
        !matches!(self, Self::StatusInvalid)
    }

    #[inline(always)]
    pub fn has_block_body(&self) -> bool {
        matches!(
            self,
            Self::StatusUTXOPendingVerification
                | Self::StatusUTXOValid
                | Self::StatusDisqualifiedFromChain
        )
    }

    #[inline(always)]
    pub fn is_utxo_valid(&self) -> bool {
        matches!(self, Self::StatusUTXOValid)
    }

    #[inline(always)]
    pub fn is_valid(&self) -> bool {
        !matches!(self, Self::StatusInvalid)
    }
}
