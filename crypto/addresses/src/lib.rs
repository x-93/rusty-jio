//! Address primitives, PQ hash commitments, and Bech32 encoding helpers for `rusty-jio`.

pub mod bech32;

use jio_hashes::{AddressPubKeyHash, Hash, HasherBase};

/// Network address prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Prefix {
    /// Mainnet address prefix (`jio`).
    Mainnet,
    /// Testnet address prefix (`jiotest`).
    Testnet,
}

impl Prefix {
    /// Returns the human-readable prefix string.
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Mainnet => "jio",
            Self::Testnet => "jiotest",
        }
    }
}

/// Address payload version byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Version {
    /// Legacy raw public key (32–33 bytes).
    PubKey = 0x00,
    /// 32-byte BLAKE3 hash commitment to a classical or post-quantum public key.
    PubKeyHashPQ = 0x02,
    /// 32-byte BLAKE3 hash commitment to a redeem script.
    ScriptHash = 0x08,
}

/// Network address representation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Address {
    /// Human-readable prefix.
    pub prefix: Prefix,
    /// Address payload version.
    pub version: Version,
    /// Address payload bytes (32-byte hash commitment for PQ addresses).
    pub payload: Vec<u8>,
}

impl Address {
    /// Constructs a compact 32-byte hash-locked PQ address (`PubKeyHashPQ`) from an algorithm tag
    /// and raw public key bytes, keeping the public key hidden until spend time.
    pub fn from_pq_pubkey(prefix: Prefix, alg_tag: u8, pubkey: &[u8]) -> Self {
        let mut hasher = AddressPubKeyHash::new();
        hasher.update([alg_tag]).update(pubkey);
        let digest = hasher.finalize();
        Self {
            prefix,
            version: Version::PubKeyHashPQ,
            payload: digest.as_bytes().to_vec(),
        }
    }

    /// Formats the address using the minimal Bech32 helper.
    pub fn encode(&self) -> String {
        let mut data = Vec::with_capacity(1 + self.payload.len());
        data.push(self.version as u8);
        data.extend_from_slice(&self.payload);
        bech32::encode(self.prefix.as_str(), &data)
    }

    /// Returns the 32-byte commitment hash if `payload` is 32 bytes.
    pub fn commitment_hash(&self) -> Option<Hash> {
        let bytes: [u8; 32] = self.payload.as_slice().try_into().ok()?;
        Some(Hash::from_bytes(bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pq_pubkey_commits_to_compact_32_byte_address() {
        let fake_mldsa_pk = vec![0xab_u8; 1_952];
        let addr = Address::from_pq_pubkey(Prefix::Testnet, 0x04, &fake_mldsa_pk);
        assert_eq!(addr.version, Version::PubKeyHashPQ);
        assert_eq!(addr.payload.len(), 32);
        assert!(addr.encode().starts_with("jiotest:"));
        assert!(addr.commitment_hash().is_some());
    }
}
