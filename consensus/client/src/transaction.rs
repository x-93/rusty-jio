//! Client transaction model.

use crate::input::TransactionInput;
use crate::output::TransactionOutput;

/// Client-side mutable transaction model.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ClientTransaction {
    /// Protocol version.
    pub version: u16,
    /// Transaction inputs.
    pub inputs: Vec<TransactionInput>,
    /// Transaction outputs.
    pub outputs: Vec<TransactionOutput>,
}
