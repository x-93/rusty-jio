//! Virtual UTXO set override helpers.

/// Marker for overriding virtual UTXO state during pruning-point sync.
#[derive(Debug, Default)]
pub struct UtxoSetOverride;
