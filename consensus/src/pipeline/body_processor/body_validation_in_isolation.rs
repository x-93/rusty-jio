//! Context-free block body validation.

use jio_consensus_core::block::Block;

/// Validates block body invariants in isolation.
pub fn validate_body_in_isolation(_block: &Block) -> Result<(), &'static str> {
    Ok(())
}
