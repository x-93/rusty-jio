//! Standard multisig script helpers.

use crate::error::TxScriptError;
use crate::result::Result;

/// Validates `m`-of-`n` multisig thresholds.
pub fn validate_multisig_threshold(required: usize, total: usize) -> Result<()> {
    if required == 0 || required > total {
        return Err(TxScriptError::InvalidScript);
    }
    Ok(())
}
