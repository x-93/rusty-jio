use super::config::MempoolConfig;
use super::errors::{MempoolError, MempoolResult};
use consensus_core::tx::Transaction;

pub const MAX_STANDARD_TX_MASS: u64 = 100_000;
pub const MAX_SCRIPT_SIZE: usize = 10_000;

pub fn check_transaction_standard(tx: &Transaction, config: &MempoolConfig) -> MempoolResult<()> {
    if config.accept_non_standard {
        return Ok(());
    }

    // 1. Check version
    if tx.version != 1 {
        return Err(MempoolError::NonStandard(format!(
            "transaction version {} is non-standard",
            tx.version
        )));
    }

    // 2. Check input scripts size
    for (i, input) in tx.inputs.iter().enumerate() {
        if input.signature_script.len() > MAX_SCRIPT_SIZE {
            return Err(MempoolError::NonStandard(format!(
                "input {} signature script length {} exceeds max {}",
                i,
                input.signature_script.len(),
                MAX_SCRIPT_SIZE
            )));
        }
    }

    // 3. Check output scripts size
    for (i, output) in tx.outputs.iter().enumerate() {
        if output.script_public_key.script().len() > MAX_SCRIPT_SIZE {
            return Err(MempoolError::NonStandard(format!(
                "output {} script length {} exceeds max {}",
                i,
                output.script_public_key.script().len(),
                MAX_SCRIPT_SIZE
            )));
        }
    }

    Ok(())
}
