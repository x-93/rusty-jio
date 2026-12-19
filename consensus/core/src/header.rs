//! BlockDAG header representation with cached hash, multi-level parents, and Serde/Borsh support.

use crate::{BlueWorkType, hashing};
use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::Hash;
use jio_utils::mem_size::MemSizeEstimator;
use serde::{Deserialize, Serialize};

/// BlockDAG header containing consensus commitments, GHOSTDAG metadata, and PoW fields.
/// @category Consensus
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
#[serde(rename_all = "camelCase")]
pub struct Header {
    /// Cached hash
    pub hash: Hash,
    /// Protocol version.
    pub version: u16,
    /// Parent block hashes grouped by superblock level (`[0]` = direct parents).
    pub parents_by_level: Vec<Vec<Hash>>,
    /// Merkle root over block transactions.
    pub hash_merkle_root: Hash,
    /// Merkle root over accepted transaction IDs in the mergeset.
    pub accepted_id_merkle_root: Hash,
    /// Multiset commitment over the virtual UTXO set.
    pub utxo_commitment: Hash,
    /// Timestamp is in milliseconds
    pub timestamp: u64,
    /// Compact difficulty target bits.
    pub bits: u32,
    /// Proof-of-work nonce.
    pub nonce: u64,
    /// Difficulty adjustment algorithm score.
    pub daa_score: u64,
    /// Cumulative blue work contributed by blue blocks.
    pub blue_work: BlueWorkType,
    /// Cumulative blue block count.
    pub blue_score: u64,
    /// Active pruning point hash.
    pub pruning_point: Hash,
}

impl Header {
    /// Constructs a new [`Header`] and computes its cached `hash` via [`Self::finalize`].
    #[allow(clippy::too_many_arguments)]
    pub fn new_finalized(
        version: u16,
        parents_by_level: Vec<Vec<Hash>>,
        hash_merkle_root: Hash,
        accepted_id_merkle_root: Hash,
        utxo_commitment: Hash,
        timestamp: u64,
        bits: u32,
        nonce: u64,
        daa_score: u64,
        blue_work: BlueWorkType,
        blue_score: u64,
        pruning_point: Hash,
    ) -> Self {
        let mut header = Self {
            hash: Default::default(), // Temp init before the finalize below
            version,
            parents_by_level,
            hash_merkle_root,
            accepted_id_merkle_root,
            utxo_commitment,
            nonce,
            timestamp,
            daa_score,
            bits,
            blue_work,
            blue_score,
            pruning_point,
        };
        header.finalize();
        header
    }

    /// Finalizes the header and recomputes the header hash
    pub fn finalize(&mut self) {
        self.hash = hashing::header::hash(self);
    }

    /// Computes the pre-PoW header commitment (with `timestamp` and `nonce` zeroed).
    pub fn pre_pow_hash(&self) -> Hash {
        hashing::header::hash_header_pre_pow(self)
    }

    /// Returns direct DAG parents (level 0), or an empty slice if none exist.
    pub fn direct_parents(&self) -> &[Hash] {
        if self.parents_by_level.is_empty() {
            &[]
        } else {
            &self.parents_by_level[0]
        }
    }

    /// WARNING: To be used for test purposes only
    pub fn from_precomputed_hash(hash: Hash, parents: Vec<Hash>) -> Header {
        Header {
            version: crate::constants::BLOCK_VERSION,
            hash,
            parents_by_level: vec![parents],
            hash_merkle_root: Default::default(),
            accepted_id_merkle_root: Default::default(),
            utxo_commitment: Default::default(),
            nonce: 0,
            timestamp: 0,
            daa_score: 0,
            bits: 0,
            blue_work: 0.into(),
            blue_score: 0,
            pruning_point: Default::default(),
        }
    }
}

impl AsRef<Header> for Header {
    fn as_ref(&self) -> &Header {
        self
    }
}

impl MemSizeEstimator for Header {
    fn estimate_mem_bytes(&self) -> usize {
        size_of::<Self>()
            + self.parents_by_level.iter().map(|l| l.len()).sum::<usize>() * size_of::<Hash>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jio_math::Uint192;
    use serde_json::Value;

    #[test]
    fn test_header_ser() {
        let header = Header::new_finalized(
            1,
            vec![vec![1.into()]],
            Default::default(),
            Default::default(),
            Default::default(),
            234,
            23,
            567,
            0,
            Uint192([0x1234567890abcfed, 0xc0dec0ffeec0ffee, 0x1234567890abcdef]),
            u64::MAX,
            Default::default(),
        );
        let json = serde_json::to_string(&header).unwrap();

        let v = serde_json::from_str::<Value>(&json).unwrap();
        let blue_work = v.get("blueWork").expect("missing `blueWork` property");
        let blue_work = blue_work.as_str().expect("`blueWork` is not a string");
        assert_eq!(
            blue_work,
            "1234567890abcdefc0dec0ffeec0ffee1234567890abcfed"
        );
        let blue_score = v.get("blueScore").expect("missing `blueScore` property");
        let blue_score: u64 = blue_score
            .as_u64()
            .expect("blueScore is not a u64 compatible value");
        assert_eq!(blue_score, u64::MAX);

        let h = serde_json::from_str::<Header>(&json).unwrap();
        assert!(h.blue_score == header.blue_score && h.blue_work == header.blue_work);

        let borsh_bytes = borsh::to_vec(&header).expect("borsh serialize");
        let borsh_decoded = Header::try_from_slice(&borsh_bytes).expect("borsh deserialize");
        assert_eq!(borsh_decoded.hash, header.hash);
        assert_eq!(borsh_decoded.blue_work, header.blue_work);
    }

    #[test]
    fn parents_by_level_prefix_isolation() {
        let a = Hash::from_u64_word(1);
        let b = Hash::from_u64_word(2);
        let c = Hash::from_u64_word(3);
        let h1 = Header::new_finalized(
            1,
            vec![vec![a, b], vec![c]],
            Default::default(),
            Default::default(),
            Default::default(),
            100,
            1,
            0,
            0,
            0.into(),
            0,
            Default::default(),
        );
        let h2 = Header::new_finalized(
            1,
            vec![vec![a], vec![b, c]],
            Default::default(),
            Default::default(),
            Default::default(),
            100,
            1,
            0,
            0,
            0.into(),
            0,
            Default::default(),
        );
        assert_ne!(h1.hash, h2.hash);
    }
}
