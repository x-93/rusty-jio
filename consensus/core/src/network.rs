//! Network type and network identifier definitions.

use std::fmt;
use std::str::FromStr;

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

/// Logical consensus network variants.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
pub enum NetworkType {
    /// Production mainnet.
    Mainnet,
    /// Public testnet.
    Testnet,
    /// Local devnet.
    Devnet,
    /// Simulation network.
    Simnet,
}

impl NetworkType {
    /// Returns the default P2P TCP port for this network type.
    pub const fn default_p2p_port(self) -> u16 {
        match self {
            Self::Mainnet => 26111,
            Self::Testnet => 26211,
            Self::Devnet => 26611,
            Self::Simnet => 26511,
        }
    }

    /// Returns the default gRPC port for this network type.
    pub const fn default_rpc_port(self) -> u16 {
        match self {
            Self::Mainnet => 26110,
            Self::Testnet => 26210,
            Self::Devnet => 26610,
            Self::Simnet => 26510,
        }
    }

    /// Returns the canonical human-readable Bech32 prefix string for this network.
    pub const fn address_prefix_str(self) -> &'static str {
        match self {
            Self::Mainnet => "jio",
            Self::Testnet => "jiotest",
            Self::Devnet => "jiodev",
            Self::Simnet => "jiosim",
        }
    }
}

impl fmt::Display for NetworkType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Mainnet => f.write_str("mainnet"),
            Self::Testnet => f.write_str("testnet"),
            Self::Devnet => f.write_str("devnet"),
            Self::Simnet => f.write_str("simnet"),
        }
    }
}

/// Network identifier pairing a [`NetworkType`] with an optional numeric suffix (e.g. `testnet-11`).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    BorshSerialize,
    BorshDeserialize,
)]
pub struct NetworkId {
    /// Base network class.
    pub network_type: NetworkType,
    /// Optional network generation suffix (e.g. `Some(1)` for `testnet-1`).
    pub suffix: Option<u32>,
}

impl NetworkId {
    /// Mainnet identifier (`jio-mainnet`).
    pub const MAINNET: Self = Self::new(NetworkType::Mainnet);
    /// Default testnet identifier (`jio-testnet-10`).
    pub const TESTNET: Self = Self::with_suffix(NetworkType::Testnet, 10);
    /// Default devnet identifier (`jio-devnet`).
    pub const DEVNET: Self = Self::new(NetworkType::Devnet);
    /// Default simnet identifier (`jio-simnet`).
    pub const SIMNET: Self = Self::new(NetworkType::Simnet);

    /// Creates a [`NetworkId`] without suffix.
    pub const fn new(network_type: NetworkType) -> Self {
        Self {
            network_type,
            suffix: None,
        }
    }

    /// Creates a [`NetworkId`] with a numeric suffix.
    pub const fn with_suffix(network_type: NetworkType, suffix: u32) -> Self {
        Self {
            network_type,
            suffix: Some(suffix),
        }
    }

    /// Returns default P2P port adjusted for optional suffix.
    pub const fn default_p2p_port(self) -> u16 {
        self.network_type.default_p2p_port()
    }

    /// Returns default RPC port.
    pub const fn default_rpc_port(self) -> u16 {
        self.network_type.default_rpc_port()
    }

    /// Returns `true` if this network is mainnet.
    pub const fn is_mainnet(self) -> bool {
        matches!(self.network_type, NetworkType::Mainnet)
    }

    /// Returns the prefixed network name string (e.g. `jio-mainnet`, `jio-devnet`).
    pub fn to_prefixed(self) -> String {
        self.to_string()
    }
}

impl From<NetworkId> for jio_addresses::Prefix {
    fn from(value: NetworkId) -> Self {
        match value.network_type {
            NetworkType::Mainnet => jio_addresses::Prefix::Mainnet,
            NetworkType::Testnet | NetworkType::Devnet | NetworkType::Simnet => {
                jio_addresses::Prefix::Testnet
            }
        }
    }
}

impl fmt::Display for NetworkId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.suffix {
            Some(s) => write!(f, "jio-{}-{s}", self.network_type),
            None => write!(f, "jio-{}", self.network_type),
        }
    }
}

/// Error returned when parsing a [`NetworkId`] string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseNetworkError(pub String);

impl fmt::Display for ParseNetworkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid network identifier: {}", self.0)
    }
}

impl std::error::Error for ParseNetworkError {}

impl FromStr for NetworkId {
    type Err = ParseNetworkError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let trimmed = s.strip_prefix("jio-").unwrap_or(s);
        let (kind_str, suffix) = match trimmed.split_once('-') {
            Some((k, suf)) => {
                let parsed = suf
                    .parse::<u32>()
                    .map_err(|_| ParseNetworkError(s.to_string()))?;
                (k, Some(parsed))
            }
            None => (trimmed, None),
        };
        let network_type = match kind_str {
            "mainnet" => NetworkType::Mainnet,
            "testnet" => NetworkType::Testnet,
            "devnet" => NetworkType::Devnet,
            "simnet" => NetworkType::Simnet,
            _ => return Err(ParseNetworkError(s.to_string())),
        };
        Ok(Self {
            network_type,
            suffix,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_id_parse_and_ports() {
        assert_eq!(NetworkId::TESTNET.to_string(), "jio-testnet-10");
        assert_eq!(
            NetworkId::from_str("jio-testnet-10"),
            Ok(NetworkId::TESTNET)
        );
        assert_eq!(NetworkId::from_str("mainnet"), Ok(NetworkId::MAINNET));
        assert_eq!(NetworkType::Mainnet.address_prefix_str(), "jio");
        assert_eq!(NetworkType::Mainnet.default_p2p_port(), 26111);
        assert_eq!(NetworkType::Mainnet.default_rpc_port(), 26110);
        assert_eq!(NetworkType::Testnet.default_p2p_port(), 26211);
        assert_eq!(NetworkType::Testnet.default_rpc_port(), 26210);
        assert_eq!(NetworkType::Simnet.default_p2p_port(), 26511);
        assert_eq!(NetworkType::Simnet.default_rpc_port(), 26510);
        assert_eq!(NetworkType::Devnet.default_p2p_port(), 26611);
        assert_eq!(NetworkType::Devnet.default_rpc_port(), 26610);
        assert!(NetworkId::from_str("unknown").is_err());
    }
}
