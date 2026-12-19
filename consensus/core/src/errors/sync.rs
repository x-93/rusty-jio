//! Sync error types.

use std::fmt;

/// Errors produced during block, header, or IBD UTXO synchronization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncError {
    /// Missing expected header locator entry.
    MissingLocator,
    /// Peer response did not match the requested sync stage.
    UnexpectedSyncState,
    /// Synced UTXO snapshot failed commitment verification.
    CorruptSyncSnapshot,
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingLocator => f.write_str("missing expected header locator entry"),
            Self::UnexpectedSyncState => f.write_str("unexpected synchronization state"),
            Self::CorruptSyncSnapshot => {
                f.write_str("IBD snapshot failed UTXO commitment verification")
            }
        }
    }
}

impl std::error::Error for SyncError {}
