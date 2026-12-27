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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuHash {
    head_hash: Hash,
    tail_hash: Hash,
    head_seq: u64,
    tail_seq: u64,
    slots: VecDeque<QueueSlot>,
    live_index: HashMap<Hash, u64>,
    dead_count: usize,
}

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

        self.cleanup_head();
        Ok(())
    }

    /// Computes the 256-bit post-quantum commitment [`Hash`] of the current queue state.
    pub fn finalize(&self) -> Hash {
        let mut hasher = QuHashFinalizeHash::new();
        hasher
            .update(self.head_hash)
            .update(self.tail_hash)
            .update(self.head_seq.to_le_bytes())
            .update(self.tail_seq.to_le_bytes())
            .update((self.live_index.len() as u64).to_le_bytes());
        hasher.finalize()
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
            chain = chain_step(chain, slot.seq, slot.digest);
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
        self.tail_hash = chain_step(self.tail_hash, seq, digest);
        self.slots.push_back(QueueSlot { seq, digest, live });
        if live {
            self.live_index.insert(digest, seq);
        } else {
            self.dead_count += 1;
        }
    }

    fn pop_front_slot(&mut self) -> Option<QueueSlot> {
        let slot = self.slots.pop_front()?;
        self.head_hash = chain_step(self.head_hash, slot.seq, slot.digest);
        self.head_seq += 1;
        if !slot.live {
            self.dead_count -= 1;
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
                let popped = self.pop_front_slot().expect("front exists");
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
                let popped = self.pop_front_slot().expect("front exists");
                self.push_tail(popped.digest, true);
            }
        }
    }
}

#[inline]
fn chain_step(prev: Hash, seq: u64, digest: Hash) -> Hash {
    let mut hasher = QuHashChainHash::new();
    hasher.update(prev).update(seq.to_le_bytes()).update(digest);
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
}
