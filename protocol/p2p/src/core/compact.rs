//! PQ-aware compact block relay types and deterministic short-tx-ID reconstruction.

use std::collections::HashMap;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::block::Block;
use jio_consensus_core::hashing::tx::id as tx_id;
use jio_consensus_core::header::Header;
use jio_consensus_core::tx::Transaction;
use jio_hashes::{Hash, blake3};
use serde::{Deserialize, Serialize};

/// Byte length of each compact-block short transaction identifier (48 bits).
pub const SHORT_TX_ID_LEN: usize = 6;
/// Domain-separation context string for deriving compact-block short-ID keys.
const SHORT_ID_KEY_CONTEXT: &str = "jio-p2p-compact-block-short-id-v1";

/// Truncated keyed BLAKE3 transaction identifier used in [`CompactBlock`].
pub type ShortTxId = [u8; SHORT_TX_ID_LEN];

/// Full transaction included directly in a [`CompactBlock`] (typically coinbase at index 0).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct PrefilledTx {
    pub index: u16,
    pub tx: Transaction,
}

/// Compact block wire payload replacing full PQ transaction bodies with 6-byte short IDs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct CompactBlock {
    pub header: Header,
    pub nonce: u64,
    pub short_ids: Vec<ShortTxId>,
    pub prefilled_txs: Vec<PrefilledTx>,
}

/// Requests only the missing transaction indexes needed to reconstruct a [`CompactBlock`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct RequestCompactBlockTxns {
    pub block_hash: Hash,
    pub missing_indexes: Vec<u16>,
}

/// Response carrying the requested missing transactions for a [`CompactBlock`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct CompactBlockTxns {
    pub block_hash: Hash,
    pub txs: Vec<Transaction>,
}

/// Outcome of reconstructing a [`CompactBlock`] against local mempool transactions.
#[derive(Debug)]
pub enum CompactReconstruction {
    /// All transactions resolved uniquely with no collisions; block is ready for validation.
    Complete(Box<Block>),
    /// One or more slots are missing or collided and must be fetched via [`RequestCompactBlockTxns`].
    Missing(Vec<u16>),
    /// Compact block structure itself is invalid (e.g., out-of-range or duplicate prefilled index).
    Invalid(&'static str),
}

enum PoolMatch {
    Unique(Transaction),
    Collision,
}

/// Derives the 32-byte BLAKE3 short-ID key for `(header_hash, nonce)`.
pub fn short_tx_id_key(header_hash: Hash, nonce: u64) -> [u8; 32] {
    let mut key_material = [0u8; 40];
    key_material[..32].copy_from_slice(&header_hash.as_bytes());
    key_material[32..40].copy_from_slice(&nonce.to_le_bytes());
    blake3::derive_key(SHORT_ID_KEY_CONTEXT, &key_material)
}

/// Computes the 6-byte keyed BLAKE3 short transaction identifier.
pub fn compute_short_tx_id(key: &[u8; 32], id: &Hash) -> ShortTxId {
    let digest = blake3::Hasher::new_keyed(key)
        .update(&id.as_bytes())
        .finalize();
    let bytes = digest.as_bytes();
    [bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5]]
}

/// Builds a [`CompactBlock`] from a full [`Block`], prefilling index 0 (coinbase) if present.
pub fn build_compact_block(block: &Block, nonce: u64) -> CompactBlock {
    let key = short_tx_id_key(block.header.hash, nonce);
    let mut prefilled_txs = Vec::new();
    let mut short_ids = Vec::with_capacity(block.transactions.len().saturating_sub(1));

    for (idx, tx) in block.transactions.iter().enumerate() {
        if idx == 0 {
            prefilled_txs.push(PrefilledTx {
                index: 0,
                tx: tx.clone(),
            });
        } else {
            let id = tx_id(tx);
            short_ids.push(compute_short_tx_id(&key, &id));
        }
    }

    CompactBlock {
        header: block.header.clone(),
        nonce,
        short_ids,
        prefilled_txs,
    }
}

fn fill_slots(
    compact: &CompactBlock,
    mempool_txs: impl IntoIterator<Item = (Hash, Transaction)>,
) -> Result<(Vec<Option<Transaction>>, Vec<u16>), &'static str> {
    let total_len = compact
        .short_ids
        .len()
        .checked_add(compact.prefilled_txs.len())
        .ok_or("compact block transaction count overflow")?;
    if total_len > usize::from(u16::MAX) {
        return Err("compact block transaction count exceeds u16 index range");
    }

    let mut slots: Vec<Option<Transaction>> = vec![None; total_len];
    let mut is_prefilled = vec![false; total_len];

    for pf in &compact.prefilled_txs {
        let idx = usize::from(pf.index);
        if idx >= total_len {
            return Err("prefilled transaction index out of bounds");
        }
        if is_prefilled[idx] {
            return Err("duplicate prefilled transaction index");
        }
        is_prefilled[idx] = true;
        slots[idx] = Some(pf.tx.clone());
    }

    let key = short_tx_id_key(compact.header.hash, compact.nonce);

    // Count duplicate short IDs inside the compact block itself so colliding slots are fetched explicitly.
    let mut compact_id_counts: HashMap<ShortTxId, usize> =
        HashMap::with_capacity(compact.short_ids.len());
    for &sid in &compact.short_ids {
        *compact_id_counts.entry(sid).or_insert(0) += 1;
    }

    // Index mempool transactions by short ID, flagging collisions instead of guessing.
    let mut pool_map: HashMap<ShortTxId, PoolMatch> = HashMap::new();
    for (id, tx) in mempool_txs {
        let sid = compute_short_tx_id(&key, &id);
        match pool_map.get_mut(&sid) {
            Some(entry) => *entry = PoolMatch::Collision,
            None => {
                pool_map.insert(sid, PoolMatch::Unique(tx));
            }
        }
    }

    let mut missing = Vec::new();
    let mut sid_iter = compact.short_ids.iter();
    for (idx, slot) in slots.iter_mut().enumerate() {
        if is_prefilled[idx] {
            continue;
        }
        let Some(&sid) = sid_iter.next() else {
            return Err("compact block short_ids count mismatch");
        };
        let is_dup_in_block = compact_id_counts.get(&sid).copied().unwrap_or(0) > 1;
        if is_dup_in_block {
            missing.push(idx as u16);
            continue;
        }
        match pool_map.get(&sid) {
            Some(PoolMatch::Unique(tx)) => {
                *slot = Some(tx.clone());
            }
            Some(PoolMatch::Collision) | None => {
                missing.push(idx as u16);
            }
        }
    }

    Ok((slots, missing))
}

/// Attempts to reconstruct a full [`Block`] from `compact` and `mempool_txs`.
///
/// Returns `Ok(block)` when every transaction resolves uniquely and the merkle root matches,
/// or `Err(missing_indexes)` for missing or colliding short IDs.
pub fn reconstruct_compact_block(
    compact: &CompactBlock,
    mempool_txs: impl IntoIterator<Item = (Hash, Transaction)>,
) -> Result<Block, Vec<u16>> {
    let (slots, missing) = match fill_slots(compact, mempool_txs) {
        Ok(res) => res,
        Err(_) => return Err(Vec::new()),
    };
    if !missing.is_empty() {
        return Err(missing);
    }
    let txs: Vec<Transaction> = slots.into_iter().flatten().collect();
    if txs.len() != compact.short_ids.len() + compact.prefilled_txs.len() {
        return Err(Vec::new());
    }
    let block = Block::new(compact.header.clone(), txs);
    if !block.verify_merkle_root() {
        return Err(Vec::new());
    }
    Ok(block)
}

/// Reconstructs a full [`Block`] from a [`CompactBlock`], mempool entries, and a
/// [`CompactBlockTxns`] delta reply for `missing_indexes`, verifying the merkle root.
pub fn reconstruct_compact_block_with_txns(
    compact: &CompactBlock,
    mempool_txs: impl IntoIterator<Item = (Hash, Transaction)>,
    missing_indexes: &[u16],
    fetched_txs: &[Transaction],
) -> CompactReconstruction {
    if missing_indexes.len() != fetched_txs.len() {
        return CompactReconstruction::Invalid("missing transaction count mismatch");
    }
    let (mut slots, still_missing) = match fill_slots(compact, mempool_txs) {
        Ok(res) => res,
        Err(msg) => return CompactReconstruction::Invalid(msg),
    };
    if still_missing != missing_indexes {
        return CompactReconstruction::Missing(still_missing);
    }
    for (&idx, tx) in missing_indexes.iter().zip(fetched_txs.iter()) {
        let pos = usize::from(idx);
        if pos >= slots.len() {
            return CompactReconstruction::Invalid("missing transaction index out of bounds");
        }
        slots[pos] = Some(tx.clone());
    }
    let mut txs = Vec::with_capacity(slots.len());
    for slot in slots {
        let Some(tx) = slot else {
            return CompactReconstruction::Invalid("unfilled transaction slot after delta merge");
        };
        txs.push(tx);
    }
    let block = Block::new(compact.header.clone(), txs);
    if !block.verify_merkle_root() {
        return CompactReconstruction::Invalid("reconstructed block merkle root mismatch");
    }
    CompactReconstruction::Complete(Box::new(block))
}
