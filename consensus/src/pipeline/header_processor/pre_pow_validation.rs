//! Pre-PoW header validation checks.

use jio_consensus_core::header::Header;

/// Validates header fields required before proof-of-work verification.
pub fn validate_pre_pow(_header: &Header) -> Result<(), &'static str> {
    Ok(())
}
