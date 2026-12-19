//! Locking script public key type.

use borsh::{BorshDeserialize, BorshSerialize};
use jio_utils::mem_size::MemSizeEstimator;
use serde::{Deserialize, Serialize};

/// Versioned script public key locked on a transaction output.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Default,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
pub struct ScriptPublicKey {
    /// Script version.
    pub version: u16,
    /// Serialized script bytes.
    pub script: Vec<u8>,
}

impl ScriptPublicKey {
    /// Creates a new [`ScriptPublicKey`] from a script version and serialized script bytes.
    pub fn new(version: u16, script: Vec<u8>) -> Self {
        Self { version, script }
    }

    /// Alias for [`Self::new`] matching vector-backed constructors.
    pub fn from_vec(version: u16, script: Vec<u8>) -> Self {
        Self { version, script }
    }

    /// Returns the script version.
    pub const fn version(&self) -> u16 {
        self.version
    }

    /// Returns the serialized script bytes.
    pub fn script(&self) -> &[u8] {
        &self.script
    }

    /// Returns `true` if the script byte payload is empty.
    pub fn is_empty(&self) -> bool {
        self.script.is_empty()
    }

    /// Returns the script byte length.
    pub fn len(&self) -> usize {
        self.script.len()
    }
}

impl MemSizeEstimator for ScriptPublicKey {
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>() + self.script.capacity()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_public_key_roundtrip_and_helpers() {
        let spk = ScriptPublicKey::from_vec(0, vec![0xaa; 34]);
        assert_eq!(spk.version(), 0);
        assert_eq!(spk.len(), 34);
        assert!(!spk.is_empty());

        let encoded = borsh::to_vec(&spk).expect("borsh encode");
        let decoded = ScriptPublicKey::try_from_slice(&encoded).expect("borsh decode");
        assert_eq!(decoded, spk);
        assert!(spk.estimate_mem_bytes() >= size_of::<ScriptPublicKey>() + 34);
    }
}
