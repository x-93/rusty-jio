//! Classical Gen1 key derivation helpers.

use crate::types::KeyAlgorithm;

/// Default algorithm for classical Gen1 accounts.
pub const GEN1_ALGORITHM: KeyAlgorithm = KeyAlgorithm::Secp256k1;
