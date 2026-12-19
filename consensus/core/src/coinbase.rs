//! Coinbase payload structures and canonical encoding.

use borsh::{BorshDeserialize, BorshSerialize};
use serde::{Deserialize, Serialize};

use crate::errors::coinbase::CoinbaseError;
use crate::tx::script_public_key::ScriptPublicKey;

/// Maximum permitted length in bytes for a serialized coinbase payload.
pub const MAX_COINBASE_PAYLOAD_LEN: usize = 4_096;

/// Fixed prefix size: `blue_score (8) + subsidy (8) + script_version (2) + script_len (2)`.
const COINBASE_HEADER_LEN: usize = 8 + 8 + 2 + 2;

/// Coinbase reward destination and miner extra data.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct CoinbaseData {
    /// Script public key receiving the block reward.
    pub script_public_key: ScriptPublicKey,
    /// Arbitrary miner extra data.
    pub extra_data: Vec<u8>,
}

/// Decoded coinbase transaction payload fields.
#[derive(
    Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct CoinbasePayloadData {
    /// Block blue score committed in the coinbase payload.
    pub blue_score: u64,
    /// Coinbase block reward subsidy in sompi.
    pub subsidy: u64,
    /// Script public key and extra data.
    pub miner_data: CoinbaseData,
}

impl CoinbasePayloadData {
    /// Serializes coinbase metadata into canonical consensus payload bytes.
    pub fn serialize_payload(&self) -> Result<Vec<u8>, CoinbaseError> {
        let script_len = u16::try_from(self.miner_data.script_public_key.len()).map_err(|_| {
            CoinbaseError::PayloadTooLarge {
                actual: self.miner_data.script_public_key.len(),
                max: MAX_COINBASE_PAYLOAD_LEN,
            }
        })?;
        let total = COINBASE_HEADER_LEN
            .saturating_add(usize::from(script_len))
            .saturating_add(self.miner_data.extra_data.len());
        if total > MAX_COINBASE_PAYLOAD_LEN {
            return Err(CoinbaseError::PayloadTooLarge {
                actual: total,
                max: MAX_COINBASE_PAYLOAD_LEN,
            });
        }

        let mut out = Vec::with_capacity(total);
        out.extend_from_slice(&self.blue_score.to_le_bytes());
        out.extend_from_slice(&self.subsidy.to_le_bytes());
        out.extend_from_slice(&self.miner_data.script_public_key.version.to_le_bytes());
        out.extend_from_slice(&script_len.to_le_bytes());
        out.extend_from_slice(self.miner_data.script_public_key.script());
        out.extend_from_slice(&self.miner_data.extra_data);
        Ok(out)
    }

    /// Parses canonical consensus coinbase payload bytes into [`CoinbasePayloadData`].
    pub fn deserialize_payload(payload: &[u8]) -> Result<Self, CoinbaseError> {
        if payload.len() < COINBASE_HEADER_LEN {
            return Err(CoinbaseError::PayloadTooShort {
                actual: payload.len(),
                min: COINBASE_HEADER_LEN,
            });
        }
        if payload.len() > MAX_COINBASE_PAYLOAD_LEN {
            return Err(CoinbaseError::PayloadTooLarge {
                actual: payload.len(),
                max: MAX_COINBASE_PAYLOAD_LEN,
            });
        }

        let blue_score = u64::from_le_bytes(payload[0..8].try_into().expect("8 bytes"));
        let subsidy = u64::from_le_bytes(payload[8..16].try_into().expect("8 bytes"));
        let script_version = u16::from_le_bytes(payload[16..18].try_into().expect("2 bytes"));
        let script_len = usize::from(u16::from_le_bytes(
            payload[18..20].try_into().expect("2 bytes"),
        ));

        let remaining = payload.len() - COINBASE_HEADER_LEN;
        if script_len > remaining {
            return Err(CoinbaseError::InvalidScriptLength {
                declared: script_len,
                remaining,
            });
        }

        let script_end = COINBASE_HEADER_LEN + script_len;
        let script = payload[COINBASE_HEADER_LEN..script_end].to_vec();
        let extra_data = payload[script_end..].to_vec();
        Ok(Self {
            blue_score,
            subsidy,
            miner_data: CoinbaseData {
                script_public_key: ScriptPublicKey::new(script_version, script),
                extra_data,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coinbase_payload_roundtrip_and_bounds() {
        let data = CoinbasePayloadData {
            blue_score: 42,
            subsidy: 50_000_000_000,
            miner_data: CoinbaseData {
                script_public_key: ScriptPublicKey::new(0, vec![0xaa; 34]),
                extra_data: b"jio-miner".to_vec(),
            },
        };
        let encoded = data.serialize_payload().expect("encode");
        let decoded = CoinbasePayloadData::deserialize_payload(&encoded).expect("decode");
        assert_eq!(decoded, data);

        assert!(matches!(
            CoinbasePayloadData::deserialize_payload(&[0_u8; 5]),
            Err(CoinbaseError::PayloadTooShort { actual: 5, min: 20 })
        ));

        let mut bad_len = encoded;
        bad_len[18] = 0xff;
        bad_len[19] = 0x0f;
        assert!(matches!(
            CoinbasePayloadData::deserialize_payload(&bad_len),
            Err(CoinbaseError::InvalidScriptLength { .. })
        ));
    }
}
