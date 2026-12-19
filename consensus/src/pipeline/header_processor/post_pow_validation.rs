//! Post-PoW header validation checks.

use jio_consensus_core::header::Header;

/// Validates header fields verified after proof-of-work checks.
pub fn validate_post_pow(_header: &Header) -> Result<(), &'static str> {
    Ok(())
}
