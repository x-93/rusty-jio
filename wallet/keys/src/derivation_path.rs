//! BIP-32/PQ derivation path parsing and hardened validation.

use std::str::FromStr;

use crate::error::WalletKeyError;
use crate::result::Result;

/// Bitmask indicating a hardened child index (`2^31`).
pub const HARDENED_BIT: u32 = 0x8000_0000;

/// Single path element inside a [`DerivationPath`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChildNumber {
    /// Raw 31-bit index.
    pub index: u32,
    /// Whether this step uses hardened derivation (`'`).
    pub hardened: bool,
}

impl ChildNumber {
    /// Returns the full 32-bit child index including [`HARDENED_BIT`] when hardened.
    pub const fn to_u32(self) -> u32 {
        if self.hardened {
            self.index | HARDENED_BIT
        } else {
            self.index
        }
    }
}

/// Hierarchical deterministic key derivation path (e.g., `m/44'/0'/0'/0'/0'`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DerivationPath {
    children: Vec<ChildNumber>,
}

impl DerivationPath {
    /// Returns the child steps in this path.
    pub fn children(&self) -> &[ChildNumber] {
        &self.children
    }

    /// Validates that every child step in this path is hardened (required for PQ keys).
    pub fn ensure_all_hardened(&self) -> Result<()> {
        for child in &self.children {
            if !child.hardened {
                return Err(WalletKeyError::NonHardenedPQNotSupported(child.index));
            }
        }
        Ok(())
    }
}

impl FromStr for DerivationPath {
    type Err = WalletKeyError;

    fn from_str(s: &str) -> Result<Self> {
        let trimmed = s.trim();
        let rest = trimmed
            .strip_prefix("m/")
            .or_else(|| (trimmed == "m").then_some(""))
            .ok_or_else(|| WalletKeyError::InvalidDerivationPath(s.to_owned()))?;
        if rest.is_empty() {
            return Ok(Self::default());
        }
        let mut children = Vec::new();
        for part in rest.split('/') {
            let (digits, hardened) =
                match part.strip_suffix('\'').or_else(|| part.strip_suffix('h')) {
                    Some(d) => (d, true),
                    None => (part, false),
                };
            let index: u32 = digits
                .parse()
                .map_err(|_| WalletKeyError::InvalidDerivationPath(s.to_owned()))?;
            if index >= HARDENED_BIT {
                return Err(WalletKeyError::InvalidDerivationPath(s.to_owned()));
            }
            children.push(ChildNumber { index, hardened });
        }
        Ok(Self { children })
    }
}
