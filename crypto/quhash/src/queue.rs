//! Post-quantum authenticated FIFO queue set commitment (`QuHash`).
//!
//! Provides a purely hash-based incremental set commitment backed by domain-separated BLAKE3:
//! - Amortized $O(1)$ per insertion and deletion (bounded queue-head inspections with a fallback
//!   compaction loop that can be $O(n)$ when live entries cluster ahead of dead tombstones).
//! - Queue length strictly bounded by $2n$ for $n$ live entries under arbitrary churn.
//! - Zero algebraic/discrete-log assumptions (immune to Shor's algorithm).

use std::collections::{HashMap, VecDeque};
use std::fmt;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::{
    Hash, Hasher, HasherBase, QuHashChainHash, QuHashElementHash, QuHashFinalizeHash,
};
use serde::{Deserialize, Serialize};

/// Maximum queue-head inspections performed per deletion to preserve $O(1)$ worst-case cost.
const MAX_CLEANUP_INSPECTIONS: usize = 6;

/// Maximum live entries rotated from head to tail per deletion.
const MAX_LIVE_ROTATIONS_PER_DELETE: usize = 2;

/// Errors returned by [`QuHash`] queue commitment operations and snapshot verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuHashError {
    /// Attempted to insert an element digest that is already live in the set.
    DuplicateElement(Hash),
    /// Attempted to remove an element digest not present in the live set.
    MissingElement(Hash),
    /// Snapshot verification failed (tampered queue, sequence gap, or mismatched commitment).
    InvalidSnapshot(&'static str),
}

impl fmt::Display for QuHashError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateElement(digest) => {
                write!(f, "element digest already exists in QuHash set: {digest}")
            }
            Self::MissingElement(digest) => {
                write!(f, "element digest does not exist in QuHash set: {digest}")
            }
            Self::InvalidSnapshot(reason) => write!(f, "invalid QuHash snapshot: {reason}"),
        }
    }
}

impl std::error::Error for QuHashError {}

/// Single slot inside the authenticated [`QuHash`] FIFO queue.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize,
)]
pub struct QueueSlot {
    /// Monotonic sequence number assigned when pushed to the tail.
    pub seq: u64,
    /// Element digest (`QuHashElementHash` output).
    pub digest: Hash,
    /// `true` while the element remains unspent/live; `false` once tombstoned.
    pub live: bool,
}

/// Serializable IBD snapshot of the authenticated queue window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct QuHashSnapshot {
    /// Rolling chain digest right before `slots.front()`.
    pub head_hash: Hash,
    /// Sequence number of `slots.front()` (equals `tail_seq` when empty).
    pub head_seq: u64,
    /// Queue slots in `[head_seq .. head_seq + slots.len())`.
    pub slots: Vec<QueueSlot>,
}

/// Post-quantum authenticated FIFO queue set commitment.
#[derive(Debug, Clone)]
pub struct QuHash {
    head_hash: Hash,
    tail_hash: Hash,
    /// `true` when one or more in-window slots were tombstoned since `tail_hash` was last synced.
    tail_hash_dirty: bool,
    head_seq: u64,
    tail_seq: u64,
    slots: VecDeque<QueueSlot>,
    live_index: HashMap<Hash, u64>,
    dead_count: usize,
}

impl PartialEq for QuHash {
    fn eq(&self, other: &Self) -> bool {
        self.head_hash == other.head_hash
            && self.head_seq == other.head_seq
            && self.tail_seq == other.tail_seq
            && self.dead_count == other.dead_count
            && self.slots == other.slots
            && self.live_index == other.live_index
    }
}

impl Eq for QuHash {}

impl Default for QuHash {
    fn default() -> Self {
        Self::new()
    }
}

impl QuHash {
    /// Creates an empty [`QuHash`] commitment state.
    pub fn new() -> Self {
        let init_hash = QuHashChainHash::hash(b"QuHashGenesis");
        Self {
            head_hash: init_hash,
            tail_hash: init_hash,
            tail_hash_dirty: false,
            head_seq: 0,
            tail_seq: 0,
            slots: VecDeque::new(),
            live_index: HashMap::new(),
            dead_count: 0,
        }
    }

    /// Returns the number of live elements currently in the set ($n$).
    pub fn len(&self) -> usize {
        self.live_index.len()
    }

    /// Returns `true` if there are no live elements in the set.
    pub fn is_empty(&self) -> bool {
        self.live_index.is_empty()
    }

    /// Returns total queue slots currently retained (live + unpopped tombstones, $\le 2n$).
    pub fn queue_len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` if raw `data` is currently live in the set.
    pub fn contains(&self, data: &[u8]) -> bool {
        self.contains_digest(&QuHashElementHash::hash(data))
    }

    /// Returns `true` if `digest` is currently live in the set.
    pub fn contains_digest(&self, digest: &Hash) -> bool {
        self.live_index.contains_key(digest)
    }

    /// Hashes `data` under `QuHashElementHash` and inserts it into the queue commitment.
    pub fn add_element(&mut self, data: &[u8]) -> Result<Hash, QuHashError> {
        let digest = QuHashElementHash::hash(data);
        self.insert_digest(digest)?;
        Ok(digest)
    }

    /// Inserts a pre-hashed 32-byte element `digest` at the tail in $O(1)$.
    pub fn insert_digest(&mut self, digest: Hash) -> Result<(), QuHashError> {
        if self.live_index.contains_key(&digest) {
            return Err(QuHashError::DuplicateElement(digest));
        }
        self.push_tail(digest, true);
        Ok(())
    }

    /// Hashes `data` under `QuHashElementHash` and removes it from the queue commitment.
    pub fn remove_element(&mut self, data: &[u8]) -> Result<(), QuHashError> {
        let digest = QuHashElementHash::hash(data);
        self.remove_digest(&digest)
    }

    /// Tombstones `digest` and runs head cleanup/rotation (amortized $O(1)$; may rotate up to
    /// $O(n)$ live entries if the fallback loop must restore the $\le 2n$ queue bound).
    pub fn remove_digest(&mut self, digest: &Hash) -> Result<(), QuHashError> {
        let Some(seq) = self.live_index.remove(digest) else {
            return Err(QuHashError::MissingElement(*digest));
        };
        let offset = usize::try_from(seq - self.head_seq).expect("seq within active queue window");
        let slot = self
            .slots
            .get_mut(offset)
            .expect("live_index offset within VecDeque");
        debug_assert!(slot.live);
        slot.live = false;
        self.dead_count += 1;
        self.tail_hash_dirty = true;

        self.cleanup_head();
        Ok(())
    }

    /// Computes the 256-bit post-quantum commitment [`Hash`] of the current queue state.
    pub fn finalize(&self) -> Hash {
        let mut hasher = QuHashFinalizeHash::new();
        hasher
            .update(self.head_hash)
            .update(self.effective_tail_hash())
            .update(self.head_seq.to_le_bytes())
            .update(self.tail_seq.to_le_bytes())
            .update((self.live_index.len() as u64).to_le_bytes());
        hasher.finalize()
    }

    fn effective_tail_hash(&self) -> Hash {
        if !self.tail_hash_dirty {
            return self.tail_hash;
        }
        let mut chain = self.head_hash;
        for slot in &self.slots {
            chain = chain_step(chain, slot.seq, slot.digest, slot.live);
        }
        chain
    }

    /// Exports an authenticated snapshot of the active queue window for IBD verification.
    pub fn snapshot(&self) -> QuHashSnapshot {
        QuHashSnapshot {
            head_hash: self.head_hash,
            head_seq: self.head_seq,
            slots: self.slots.iter().copied().collect(),
        }
    }

    /// Reconstructs and cryptographically verifies a [`QuHash`] from an IBD [`QuHashSnapshot`]
    /// against an expected `utxo_commitment`.
    pub fn from_verified_snapshot(
        snapshot: QuHashSnapshot,
        expected_commitment: &Hash,
    ) -> Result<Self, QuHashError> {
        let mut chain = snapshot.head_hash;
        let mut expected_seq = snapshot.head_seq;
        let mut slots = VecDeque::with_capacity(snapshot.slots.len());
        let mut live_index = HashMap::new();
        let mut dead_count = 0_usize;

        for slot in snapshot.slots {
            if slot.seq != expected_seq {
                return Err(QuHashError::InvalidSnapshot(
                    "non-contiguous sequence number",
                ));
            }
            chain = chain_step(chain, slot.seq, slot.digest, slot.live);
            if slot.live {
                if live_index.insert(slot.digest, slot.seq).is_some() {
                    return Err(QuHashError::InvalidSnapshot("duplicate live element"));
                }
            } else {
                dead_count += 1;
            }
            slots.push_back(slot);
            expected_seq = expected_seq
                .checked_add(1)
                .ok_or(QuHashError::InvalidSnapshot("sequence overflow"))?;
        }

        if slots.len() > live_index.len().saturating_mul(2) {
            return Err(QuHashError::InvalidSnapshot("queue exceeds 2n size bound"));
        }

        let reconstructed = Self {
            head_hash: snapshot.head_hash,
            tail_hash: chain,
            tail_hash_dirty: false,
            head_seq: snapshot.head_seq,
            tail_seq: expected_seq,
            slots,
            live_index,
            dead_count,
        };

        if reconstructed.finalize() != *expected_commitment {
            return Err(QuHashError::InvalidSnapshot("commitment mismatch"));
        }
        Ok(reconstructed)
    }

    fn push_tail(&mut self, digest: Hash, live: bool) {
        let seq = self.tail_seq;
        self.tail_seq = self.tail_seq.checked_add(1).expect("u64 sequence space");
        if !self.tail_hash_dirty {
            self.tail_hash = chain_step(self.tail_hash, seq, digest, live);
        }
        self.slots.push_back(QueueSlot { seq, digest, live });
        if live {
            self.live_index.insert(digest, seq);
        } else {
            self.dead_count += 1;
        }
    }

    fn pop_front_slot(&mut self) -> Option<QueueSlot> {
        let slot = self.slots.pop_front()?;
        self.head_hash = chain_step(self.head_hash, slot.seq, slot.digest, slot.live);
        self.head_seq += 1;
        if !slot.live {
            self.dead_count -= 1;
        }
        if self.slots.is_empty() {
            self.tail_hash = self.head_hash;
            self.tail_hash_dirty = false;
        }
        Some(slot)
    }

    fn cleanup_head(&mut self) {
        if self.live_index.is_empty() {
            while let Some(slot) = self.pop_front_slot() {
                debug_assert!(!slot.live);
            }
            return;
        }

        let mut inspections = 0_usize;
        let mut live_rotated = 0_usize;
        while inspections < MAX_CLEANUP_INSPECTIONS {
            let Some(&front) = self.slots.front() else {
                break;
            };
            if !front.live {
                self.pop_front_slot();
                inspections += 1;
            } else if live_rotated < MAX_LIVE_ROTATIONS_PER_DELETE && self.dead_count > 0 {
                let Some(popped) = self.pop_front_slot() else {
                    break;
                };
                self.push_tail(popped.digest, true);
                live_rotated += 1;
                inspections += 1;
            } else {
                break;
            }
        }

        // Preserve strict <= 2n queue size bound if leading dead slots were exposed on the final step.
        while self.slots.len() > self.live_index.len().saturating_mul(2) {
            let Some(&front) = self.slots.front() else {
                break;
            };
            if !front.live {
                self.pop_front_slot();
            } else {
                let Some(popped) = self.pop_front_slot() else {
                    break;
                };
                self.push_tail(popped.digest, true);
            }
        }
    }
}

#[inline]
fn chain_step(prev: Hash, seq: u64, digest: Hash, live: bool) -> Hash {
    let mut hasher = QuHashChainHash::new();
    hasher
        .update(prev)
        .update(seq.to_le_bytes())
        .update(digest)
        .update([u8::from(live)]);
    hasher.finalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quhash_insert_remove_snapshot_and_tamper_rejection() {
        let mut q = QuHash::new();
        let d1 = q.add_element(b"utxo-1").expect("insert 1");
        let d2 = q.add_element(b"utxo-2").expect("insert 2");
        let d3 = q.add_element(b"utxo-3").expect("insert 3");
        assert_eq!(q.len(), 3);
        assert!(q.contains(b"utxo-2"));

        let commit_before_remove = q.finalize();
        q.remove_digest(&d1).expect("remove 1");
        assert_eq!(q.len(), 2);
        assert!(!q.contains_digest(&d1));
        let commit_after_remove = q.finalize();
        assert_ne!(commit_before_remove, commit_after_remove);

        // Snapshot verifies against commitment and rejects tampering.
        let snap = q.snapshot();
        let restored = QuHash::from_verified_snapshot(snap.clone(), &commit_after_remove)
            .expect("valid snapshot");
        assert_eq!(restored.finalize(), commit_after_remove);
        assert!(restored.contains_digest(&d2));
        assert!(restored.contains_digest(&d3));

        let mut bad_snap = snap;
        if let Some(first) = bad_snap.slots.first_mut() {
            first.digest = Hash::ZERO;
        }
        assert_eq!(
            QuHash::from_verified_snapshot(bad_snap, &commit_after_remove),
            Err(QuHashError::InvalidSnapshot("commitment mismatch"))
        );

        // Fail closed on duplicate insert or missing delete.
        assert_eq!(q.insert_digest(d2), Err(QuHashError::DuplicateElement(d2)));
        assert_eq!(q.remove_digest(&d1), Err(QuHashError::MissingElement(d1)));
    }

    #[test]
    fn quhash_maintains_2n_queue_bound_under_adversarial_churn() {
        let mut q = QuHash::new();
        let mut live = Vec::new();
        for i in 0_u64..200 {
            let d = QuHashElementHash::hash(i.to_le_bytes());
            q.insert_digest(d).expect("insert");
            live.push(d);
            assert!(q.queue_len() <= 2 * q.len());
        }

        // Delete newest elements in reverse order (worst case for FIFO head rotation).
        while let Some(d) = live.pop() {
            q.remove_digest(&d).expect("remove");
            assert!(
                q.queue_len() <= 2 * q.len(),
                "queue_len {} exceeded 2 * {}",
                q.queue_len(),
                q.len()
            );
        }
        assert_eq!(q.len(), 0);
        assert_eq!(q.queue_len(), 0);

        // Also test interleaved churn: insert 2, delete oldest, delete newest.
        let mut next_id = 1_000_u64;
        for step in 0..300 {
            for _ in 0..2 {
                let d = QuHashElementHash::hash(next_id.to_le_bytes());
                next_id += 1;
                q.insert_digest(d).expect("insert");
                live.push(d);
            }
            let victim = if step % 2 == 0 {
                live.remove(0)
            } else {
                live.pop().expect("non-empty")
            };
            q.remove_digest(&victim).expect("remove victim");
            assert!(q.queue_len() <= 2 * q.len());
        }

        let snap = q.snapshot();
        let commitment = q.finalize();
        let verified =
            QuHash::from_verified_snapshot(snap, &commitment).expect("snapshot verifies");
        assert_eq!(verified.len(), live.len());
    }

    fn build_digest(id: u64) -> Hash {
        QuHashElementHash::hash(id.to_le_bytes())
    }

    fn assert_snapshot_roundtrip(q: &QuHash) -> QuHash {
        let commitment = q.finalize();
        let snap = q.snapshot();
        let restored =
            QuHash::from_verified_snapshot(snap, &commitment).expect("valid snapshot round-trip");
        assert_eq!(restored, *q);
        assert_eq!(restored.finalize(), commitment);
        assert!(!restored.tail_hash_dirty);
        assert_eq!(restored.tail_hash, q.effective_tail_hash());
        restored
    }

    #[test]
    fn quhash_snapshot_roundtrip_all_lifecycle_states() {
        // (a) Clean live queue (no removals, clean tail cache).
        let mut q = QuHash::new();
        let mut digests = Vec::new();
        for i in 0_u64..12 {
            let d = build_digest(i);
            q.insert_digest(d).expect("insert clean");
            digests.push(d);
        }
        assert!(!q.tail_hash_dirty);
        assert_eq!(q.dead_count, 0);
        let _ = assert_snapshot_roundtrip(&q);

        // (b) Queue with middle tombstones strictly between head and tail.
        q.remove_digest(&digests[5]).expect("remove middle 5");
        q.remove_digest(&digests[6]).expect("remove middle 6");
        assert!(q.tail_hash_dirty);
        assert!(q.dead_count > 0);
        assert!(q.slots.front().expect("non-empty").live);
        assert!(q.slots.back().expect("non-empty").live);
        assert!(
            q.slots
                .iter()
                .skip(1)
                .take(q.slots.len().saturating_sub(2))
                .any(|slot| !slot.live),
            "expected at least one middle tombstone"
        );
        let _ = assert_snapshot_roundtrip(&q);

        // (c) insert_digest AFTER remove_digest while tail_hash_dirty is true.
        assert!(q.tail_hash_dirty);
        let stale_tail_hash = q.tail_hash;
        for i in 100_u64..104 {
            let d = build_digest(i);
            q.insert_digest(d).expect("insert on dirty tail");
            digests.push(d);
        }
        assert!(q.tail_hash_dirty);
        assert_eq!(q.tail_hash, stale_tail_hash);
        assert_ne!(q.tail_hash, q.effective_tail_hash());
        let restored_dirty = assert_snapshot_roundtrip(&q);
        // Further mutation after restore must stay in exact lockstep.
        let extra = build_digest(200);
        q.insert_digest(extra).expect("insert extra live");
        let mut restored_dirty = restored_dirty;
        restored_dirty
            .insert_digest(extra)
            .expect("insert extra restored");
        assert_eq!(restored_dirty, q);
        assert_eq!(restored_dirty.finalize(), q.finalize());

        // (d) Queue after cleanup_head() pops dead slots and rotates live slots.
        let mut q_rot = QuHash::new();
        let rot_digests: Vec<Hash> = (0_u64..12)
            .map(|i| {
                let d = build_digest(1_000 + i);
                q_rot.insert_digest(d).expect("insert rot");
                d
            })
            .collect();
        // Pop dead head slot (head_seq advances 0 -> 1).
        q_rot.remove_digest(&rot_digests[0]).expect("pop head");
        assert_eq!(q_rot.head_seq, 1);
        // Rotate live slots 1, 2 to tail while exposing tombstone 3 at front.
        q_rot.remove_digest(&rot_digests[3]).expect("rotate live");
        // Pop tombstones 3 & 5 and rotate live slot 4.
        q_rot
            .remove_digest(&rot_digests[5])
            .expect("pop and rotate");
        // Leave a tombstone present after pops & rotations (6, 7 rotate; loop stops before 9).
        q_rot
            .remove_digest(&rot_digests[9])
            .expect("leave tombstone");
        assert!(q_rot.head_seq > 1);
        assert!(q_rot.tail_seq > 12);
        assert!(q_rot.dead_count > 0);
        assert!(q_rot.tail_hash_dirty);
        let _ = assert_snapshot_roundtrip(&q_rot);

        // (e) Queue drained completely back to empty (with non-zero sequence history).
        for d in rot_digests {
            if q_rot.contains_digest(&d) {
                q_rot.remove_digest(&d).expect("drain");
            }
        }
        assert!(q_rot.is_empty());
        assert_eq!(q_rot.len(), 0);
        assert_eq!(q_rot.queue_len(), 0);
        assert_eq!(q_rot.dead_count, 0);
        assert_eq!(q_rot.head_seq, q_rot.tail_seq);
        assert!(q_rot.head_seq > 0);
        assert!(!q_rot.tail_hash_dirty);
        let restored_empty = assert_snapshot_roundtrip(&q_rot);
        assert_ne!(restored_empty.finalize(), QuHash::new().finalize());
    }

    #[test]
    fn quhash_snapshot_rejects_live_flag_and_field_forgeries() {
        let mut q = QuHash::new();
        let digests: Vec<Hash> = (0_u64..10)
            .map(|i| {
                let d = build_digest(500 + i);
                q.insert_digest(d).expect("insert");
                d
            })
            .collect();
        // Keep middle tombstones and live slots simultaneously in the window.
        q.remove_digest(&digests[5]).expect("remove 5");
        assert!(q.dead_count > 0);
        assert!(q.len() >= 2);

        let commitment = q.finalize();
        let valid_snap = q.snapshot();
        let dead_idx = valid_snap
            .slots
            .iter()
            .position(|slot| !slot.live)
            .expect("tombstone present");
        let live_idx = valid_snap
            .slots
            .iter()
            .position(|slot| slot.live)
            .expect("live slot present");
        let second_live_idx = valid_snap
            .slots
            .iter()
            .enumerate()
            .find_map(|(i, slot)| (slot.live && i != live_idx).then_some(i))
            .expect("second live slot present");

        // 1. Single tombstone flip: live false -> true.
        let mut single_flip = valid_snap.clone();
        single_flip.slots[dead_idx].live = true;
        assert_eq!(
            QuHash::from_verified_snapshot(single_flip, &commitment),
            Err(QuHashError::InvalidSnapshot("commitment mismatch"))
        );

        // 2. Balanced swap: A (false -> true) and B (true -> false), preserving live_count & slots.len().
        let orig_live_count = valid_snap.slots.iter().filter(|slot| slot.live).count();
        let mut balanced_swap = valid_snap.clone();
        balanced_swap.slots[dead_idx].live = true;
        balanced_swap.slots[live_idx].live = false;
        assert_eq!(balanced_swap.slots.len(), valid_snap.slots.len());
        assert_eq!(
            balanced_swap.slots.iter().filter(|slot| slot.live).count(),
            orig_live_count
        );
        assert_eq!(
            QuHash::from_verified_snapshot(balanced_swap, &commitment),
            Err(QuHashError::InvalidSnapshot("commitment mismatch"))
        );

        // 3. Swapped seq numbers.
        let mut swapped_seq = valid_snap.clone();
        let tmp_seq = swapped_seq.slots[0].seq;
        swapped_seq.slots[0].seq = swapped_seq.slots[1].seq;
        swapped_seq.slots[1].seq = tmp_seq;
        assert_eq!(
            QuHash::from_verified_snapshot(swapped_seq, &commitment),
            Err(QuHashError::InvalidSnapshot(
                "non-contiguous sequence number"
            ))
        );

        // 4. Tampered seq (single slot jump).
        let mut tampered_seq = valid_snap.clone();
        tampered_seq.slots[0].seq += 1;
        assert_eq!(
            QuHash::from_verified_snapshot(tampered_seq, &commitment),
            Err(QuHashError::InvalidSnapshot(
                "non-contiguous sequence number"
            ))
        );

        // 5. Uniformly shifted contiguous seq (bypasses contiguity check, must fail commitment).
        let mut shifted_seq = valid_snap.clone();
        shifted_seq.head_seq += 1;
        for slot in &mut shifted_seq.slots {
            slot.seq += 1;
        }
        assert_eq!(
            QuHash::from_verified_snapshot(shifted_seq, &commitment),
            Err(QuHashError::InvalidSnapshot("commitment mismatch"))
        );

        // 6. Tampered digest (live slot and dead slot).
        let mut tampered_live_digest = valid_snap.clone();
        tampered_live_digest.slots[live_idx].digest = build_digest(9_999);
        assert_eq!(
            QuHash::from_verified_snapshot(tampered_live_digest, &commitment),
            Err(QuHashError::InvalidSnapshot("commitment mismatch"))
        );

        let mut tampered_dead_digest = valid_snap.clone();
        tampered_dead_digest.slots[dead_idx].digest = build_digest(9_998);
        assert_eq!(
            QuHash::from_verified_snapshot(tampered_dead_digest, &commitment),
            Err(QuHashError::InvalidSnapshot("commitment mismatch"))
        );

        // 7. Duplicate live digest.
        let mut dup_live = valid_snap;
        dup_live.slots[second_live_idx].digest = dup_live.slots[live_idx].digest;
        assert_eq!(
            QuHash::from_verified_snapshot(dup_live, &commitment),
            Err(QuHashError::InvalidSnapshot("duplicate live element"))
        );
    }
}
