//! Classification of standard classical and post-quantum transaction scripts.

/// Recognized script templates matched by exact opcode framing and length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptClass {
    /// Non-standard script bytes.
    NonStandard,
    /// Legacy pay-to-public-key script (`<32-byte push (0x20)> <pk[32]> OP_CHECKSIG (0xac)`).
    PubKey,
    /// Pay-to-32-byte PQ public-key commitment (`0xaa <hash[32]> 0xab`).
    PubKeyHashPQ,
    /// Direct ML-DSA-65 public-key script (`0xb0 <pk[1952]> 0xb0`).
    PubKeyMLDSA,
    /// Direct SLH-DSA-128s public-key script (`0xae <pk[32]> 0xaf`).
    PubKeySLHDSA,
    /// Hybrid Schnorr + ML-DSA-65 public-key hash commitment (`0xac <hash[32]> 0xad`).
    PubKeyHybrid,
    /// Pay-to-script-hash script (`0xaa <hash[32]> 0x87`).
    ScriptHash,
}

impl ScriptClass {
    /// Classifies a raw script byte slice by exact prefix/suffix opcodes and length.
    pub fn from_script(script: &[u8]) -> Self {
        match script {
            [0xaa, .., 0xab] if script.len() == 34 => Self::PubKeyHashPQ,
            [0xac, .., 0xad] if script.len() == 34 => Self::PubKeyHybrid,
            [0xae, .., 0xaf] if script.len() == 34 => Self::PubKeySLHDSA,
            [0xaa, .., 0x87] if script.len() == 34 => Self::ScriptHash,
            [0x20, .., 0xac] if script.len() == 34 => Self::PubKey,
            [0x21, .., 0xac] if script.len() == 35 => Self::PubKey,
            [0xb0, .., 0xb0] if script.len() == 1_954 => Self::PubKeyMLDSA,
            _ => Self::NonStandard,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_only_exact_opcode_templates() {
        let mut pq = vec![0xaa];
        pq.extend_from_slice(&[1_u8; 32]);
        pq.push(0xab);
        assert_eq!(ScriptClass::from_script(&pq), ScriptClass::PubKeyHashPQ);

        let random_34 = vec![0xff_u8; 34];
        assert_eq!(
            ScriptClass::from_script(&random_34),
            ScriptClass::NonStandard
        );

        let random_35 = vec![0xff_u8; 35];
        assert_eq!(
            ScriptClass::from_script(&random_35),
            ScriptClass::NonStandard
        );
    }
}
