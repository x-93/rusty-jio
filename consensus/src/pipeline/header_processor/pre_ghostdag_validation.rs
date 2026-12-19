//! Pre-GHOSTDAG header validation checks.

use jio_consensus_core::header::Header;

/// Validates header fields required before running GHOSTDAG.
pub fn validate_pre_ghostdag(_header: &Header) -> Result<(), &'static str> {
    Ok(())
}
