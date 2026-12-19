//! Legacy Gen0 key derivation helpers.

use crate::types::KeyAlgorithm;

/// Default algorithm for legacy Gen0 accounts.
pub const GEN0_ALGORITHM: KeyAlgorithm = KeyAlgorithm::Secp256k1;
