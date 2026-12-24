//! Standard multisig script helpers.

use crate::error::TxScriptError;
use crate::result::Result;

/// Maximum number of public keys permitted in a standard multisig script.
pub const MAX_MULTISIG_PUBKEYS: usize = 20;

/// Validates `m`-of-`n` multisig thresholds.
pub fn validate_multisig_threshold(required: usize, total: usize) -> Result<()> {
    if required == 0 || required > total || total > MAX_MULTISIG_PUBKEYS {
        return Err(TxScriptError::InvalidScript);
    }
    Ok(())
}
