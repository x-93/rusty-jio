//! Client consensus utilities.

use crate::output::TransactionOutput;

/// Sums the total value across transaction outputs.
pub fn total_output_value(outputs: &[TransactionOutput]) -> u64 {
    outputs
        .iter()
        .fold(0_u64, |acc, o| acc.saturating_add(o.value))
}
