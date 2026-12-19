//! Key derivation trait contracts.

use crate::derivation_path::DerivationPath;
use crate::privatekey::PrivateKey;
use crate::result::Result;

/// Derives child [`PrivateKey`] instances from a [`DerivationPath`].
pub trait DerivePrivateKey {
    /// Derives the private key at `path`.
    fn derive_path(&self, path: &DerivationPath) -> Result<PrivateKey>;
}
