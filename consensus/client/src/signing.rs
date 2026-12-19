//! Signing workflow primitives.

use crate::transaction::ClientTransaction;

/// Signs `tx` in place (placeholder).
pub fn sign_transaction(tx: &mut ClientTransaction) -> usize {
    tx.inputs.len()
}
