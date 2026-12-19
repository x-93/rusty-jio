//! Public key batch generator helpers.

use crate::derivation_path::DerivationPath;
use crate::privkeygen::PrivateKeyGenerator;
use crate::publickey::PublicKey;
use crate::result::Result;

/// Derives pre-computed public keys from a [`PrivateKeyGenerator`] for watch-only exports.
pub fn derive_public_key_batch(
    generator: &PrivateKeyGenerator,
    paths: &[DerivationPath],
) -> Result<Vec<PublicKey>> {
    paths
        .iter()
        .map(|path| generator.derive(path)?.public_key())
        .collect()
}
