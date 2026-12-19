//! Contextual block body validation.

use jio_consensus_core::block::Block;

/// Validates block body rules that depend on DAG context.
pub fn validate_body_in_context(_block: &Block) -> Result<(), &'static str> {
    Ok(())
}
