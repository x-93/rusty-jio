//! Transaction signing status primitives.

use crate::tx::{MutableTransaction, Transaction};

/// Signing outcome for a transaction or PSKT bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Signed {
    /// All inputs have valid signatures and the transaction is ready for broadcast.
    Fully(Transaction),
    /// One or more inputs still require additional signatures (e.g. multisig/PSKT).
    Partially(MutableTransaction),
}

/// Summary status tag for transaction signing progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignResult {
    /// All inputs signed.
    FullySigned,
    /// One or more inputs still require signatures.
    PartiallySigned,
}

impl Signed {
    /// Returns the high-level [`SignResult`] status for this [`Signed`] transaction.
    pub const fn status(&self) -> SignResult {
        match self {
            Self::Fully(_) => SignResult::FullySigned,
            Self::Partially(_) => SignResult::PartiallySigned,
        }
    }
}
