//! BIP-32/BIP-39-style derivation paths and BLAKE3 seed derivation for `rusty-jio`.

pub mod mnemonic;

use std::fmt;
use std::str::FromStr;

use thiserror::Error;
use zeroize::ZeroizeOnDrop;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum Bip32Error {
    #[error("invalid derivation path: {0}")]
    InvalidPath(String),
    #[error("invalid child number: {0}")]
    InvalidChildNumber(String),
    #[error("invalid seed length: expected >= 16 bytes, got {0}")]
    InvalidSeedLength(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChildNumber {
    pub index: u32,
    pub hardened: bool,
}

impl ChildNumber {
    pub const fn new(index: u32, hardened: bool) -> Self {
        Self { index, hardened }
    }

    pub const fn to_u32(self) -> u32 {
        if self.hardened {
            self.index | 0x8000_0000
        } else {
            self.index & 0x7fff_ffff
        }
    }
}

impl fmt::Display for ChildNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.hardened {
            write!(f, "{}'", self.index)
        } else {
            write!(f, "{}", self.index)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DerivationPath {
    pub children: Vec<ChildNumber>,
}

impl FromStr for DerivationPath {
    type Err = Bip32Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.trim();
        let rest = trimmed
            .strip_prefix("m/")
            .or_else(|| (trimmed == "m").then_some(""))
            .ok_or_else(|| Bip32Error::InvalidPath(s.to_string()))?;
        if rest.is_empty() {
            return Ok(Self {
                children: Vec::new(),
            });
        }
        let mut children = Vec::new();
        for part in rest.split('/') {
            let (num_str, hardened) = if let Some(stripped) = part.strip_suffix('\'') {
                (stripped, true)
            } else if let Some(stripped) = part.strip_suffix('h') {
                (stripped, true)
            } else {
                (part, false)
            };
            let index: u32 = num_str
                .parse()
                .map_err(|_| Bip32Error::InvalidChildNumber(part.to_string()))?;
            if index >= 0x8000_0000 {
                return Err(Bip32Error::InvalidChildNumber(part.to_string()));
            }
            children.push(ChildNumber::new(index, hardened));
        }
        Ok(Self { children })
    }
}

#[derive(Clone, ZeroizeOnDrop)]
pub struct Seed {
    bytes: [u8; 64],
}

impl Seed {
    pub fn from_entropy(entropy: &[u8], passphrase: &str) -> Result<Self, Bip32Error> {
        if entropy.len() < 16 {
            return Err(Bip32Error::InvalidSeedLength(entropy.len()));
        }
        let mut hasher = blake3::Hasher::new_derive_key("rusty-jio-bip32-seed-v1");
        hasher.update(&(entropy.len() as u64).to_le_bytes());
        hasher.update(entropy);
        hasher.update(&(passphrase.len() as u64).to_le_bytes());
        hasher.update(passphrase.as_bytes());
        let mut bytes = [0u8; 64];
        hasher.finalize_xof().fill(&mut bytes);
        Ok(Self { bytes })
    }

    pub fn as_bytes(&self) -> &[u8; 64] {
        &self.bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derivation_path_parses_hardened_and_normal_indices() {
        let path: DerivationPath = "m/44'/111111'/0'/0/1".parse().unwrap();
        assert_eq!(path.children.len(), 5);
        assert!(path.children[0].hardened);
        assert_eq!(path.children[0].index, 44);
        assert!(!path.children[4].hardened);
        assert_eq!(path.children[4].index, 1);
    }
}
