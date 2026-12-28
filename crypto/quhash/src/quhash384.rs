//! Exact Dec 9, 2026 `QuHash384` post-quantum incremental set commitment.
//!
//! Implements the Kaspa Research paper specification (*QuHash: A Hash-Based Incremental
//! Set Commitment*, Newman/Sutton/FreshAir08):
//! - $\lambda = 384$-bit (`48`-byte) digests via domain-separated BLAKE3 XOF.
//! - Fixed cleanup budget $k = 6$ per deletion with `chain_after` cached per slot:
//!   - Insertion: **exact** `1` link hash, $O(1)$ worst-case.
//!   - Deletion: **at most** `7` link hashes (`1` append + at most `6` rotations, `0` on pop),
//!     $O(1)$ worst-case with no rotation cap and no $O(n)$ fallback loop.
//! - Always-clean `tail_hash` ($O(1)$ single-hash `commitment()`).
//! - Root commitment encodes queue length in a fixed-width unsigned `49`-byte (`392`-bit
//!   $\ge \lambda + 3$) little-endian integer to prevent cycle-prepending attacks (§5).
//! - Opening verification enforces alternating per-element signs, $L \le 2n$, and full
//!   continuation soundness (Appendix A.2).

use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_hashes::blake3;

/// Output digest width in bytes ($\lambda = 384$ bits).
pub const QUHASH384_DIGEST_BYTES: usize = 48;

/// Fixed cleanup budget $k = 6$ popped per deletion (Paper §3).
pub const QUHASH384_CLEANUP_BUDGET: usize = 6;

/// Fixed unsigned length encoding width in bytes ($392$ bits $\ge \lambda + 3 = 387$ bits, Paper §5).
const QUHASH384_LEN_BYTES: usize = 49;

const DOMAIN_INIT: &str = "rusty-jio.quhash384.init.v1";
const DOMAIN_ELEM: &str = "rusty-jio.quhash384.elem.v1";
const DOMAIN_LINK: &str = "rusty-jio.quhash384.link.v1";
const DOMAIN_ROOT: &str = "rusty-jio.quhash384.root.v1";

/// 384-bit (`48`-byte) `QuHash384` digest.
pub type Digest384 = [u8; QUHASH384_DIGEST_BYTES];

fn init_hash() -> Digest384 {
    let mut out = [0u8; QUHASH384_DIGEST_BYTES];
    blake3::Hasher::new_derive_key(DOMAIN_INIT)
        .finalize_xof()
        .fill(&mut out);
    out
}

/// Computes the domain-separated 384-bit element digest for arbitrary bytes.
pub fn hash_element(bytes: &[u8]) -> Digest384 {
    let mut out = [0u8; QUHASH384_DIGEST_BYTES];
    let mut hasher = blake3::Hasher::new_derive_key(DOMAIN_ELEM);
    hasher.update(bytes);
    hasher.finalize_xof().fill(&mut out);
    out
}

fn link(state: &Digest384, sign: bool, element: &Digest384) -> Digest384 {
    let mut out = [0u8; QUHASH384_DIGEST_BYTES];
    let mut hasher = blake3::Hasher::new_derive_key(DOMAIN_LINK);
    hasher.update(state);
    hasher.update(&[u8::from(sign)]);
    hasher.update(element);
    hasher.finalize_xof().fill(&mut out);
    out
}

fn root(head_hash: &Digest384, len: u64, tail_hash: &Digest384) -> Digest384 {
    let mut len_buf = [0u8; QUHASH384_LEN_BYTES];
    len_buf[..8].copy_from_slice(&len.to_le_bytes());
    let mut out = [0u8; QUHASH384_DIGEST_BYTES];
    let mut hasher = blake3::Hasher::new_derive_key(DOMAIN_ROOT);
    hasher.update(head_hash);
    hasher.update(&len_buf);
    hasher.update(tail_hash);
    hasher.finalize_xof().fill(&mut out);
    out
}

fn fmt_digest_prefix(digest: &Digest384, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    for byte in &digest[..8] {
        write!(f, "{byte:02x}")?;
    }
    f.write_str("..")
}

/// Errors returned by [`QuHash384`] operations and opening verification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuHash384Error {
    /// Attempted to insert an element digest already present in the live set.
    DuplicateElement(Digest384),
    /// Attempted to remove an element digest not present in the live set.
    MissingElement(Digest384),
    /// Opening contains consecutive events with identical sign for the same element.
    NonAlternatingSigns(Digest384),
    /// Opening violates the Lemma 1 queue length bound ($L \le 2n$).
    QueueBoundExceeded {
        /// Queue event count $L$.
        queue_len: usize,
        /// Live set cardinality $n$.
        live_len: usize,
    },
    /// Recomputed commitment root does not match the expected commitment.
    CommitmentMismatch,
}

impl fmt::Display for QuHash384Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateElement(d) => {
                f.write_str("element digest already exists in QuHash384 set: ")?;
                fmt_digest_prefix(d, f)
            }
            Self::MissingElement(d) => {
                f.write_str("element digest does not exist in QuHash384 set: ")?;
                fmt_digest_prefix(d, f)
            }
            Self::NonAlternatingSigns(d) => {
                f.write_str("non-alternating event signs in QuHash384 opening for: ")?;
                fmt_digest_prefix(d, f)
            }
            Self::QueueBoundExceeded {
                queue_len,
                live_len,
            } => write!(
                f,
                "QuHash384 opening exceeds queue bound L <= 2n: L={queue_len}, n={live_len}"
            ),
            Self::CommitmentMismatch => f.write_str("QuHash384 commitment root mismatch"),
        }
    }
}

impl std::error::Error for QuHash384Error {}

/// Single wire event in a [`QuHash384Opening`] (head-to-tail order, omitting `chain_after`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct QuHash384Event {
    /// `true` for `+x` (insert), `false` for `-x` (remove).
    pub sign: bool,
    /// 384-bit element digest.
    pub element: Digest384,
}

/// Serializable opening witness for a [`QuHash384`] commitment.
#[derive(Debug, Clone, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct QuHash384Opening {
    /// Rolling chain digest immediately preceding `events[0]`.
    pub head_hash: Digest384,
    /// Queue events in strict head-to-tail order.
    pub events: Vec<QuHash384Event>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InternalEvent {
    sign: bool,
    element: Digest384,
    chain_after: Digest384,
}

/// Paper-spec `QuHash384` incremental set commitment with strict worst-case $O(1)$ updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuHash384 {
    head_hash: Digest384,
    tail_hash: Digest384,
    slots: VecDeque<InternalEvent>,
    minus_counts: HashMap<Digest384, u64>,
    live_set: HashSet<Digest384>,
    last_link_hashes: usize,
}

impl Default for QuHash384 {
    fn default() -> Self {
        Self::new()
    }
}

impl QuHash384 {
    /// Creates an empty [`QuHash384`] state initialized with $p_0 = H_{\text{init}}(\varepsilon)$.
    pub fn new() -> Self {
        let genesis = init_hash();
        Self {
            head_hash: genesis,
            tail_hash: genesis,
            slots: VecDeque::new(),
            minus_counts: HashMap::new(),
            live_set: HashSet::new(),
            last_link_hashes: 0,
        }
    }

    /// Returns the number of live elements $n$.
    pub fn len(&self) -> usize {
        self.live_set.len()
    }

    /// Returns `true` if the live set is empty.
    pub fn is_empty(&self) -> bool {
        self.live_set.is_empty()
    }

    /// Returns the current queue length $L$ (events retained between `head_hash` and `tail_hash`).
    pub fn queue_len(&self) -> usize {
        self.slots.len()
    }

    /// Returns `true` if `digest` is currently in the live set.
    pub fn contains_digest(&self, digest: &Digest384) -> bool {
        self.live_set.contains(digest)
    }

    /// Returns `true` if `hash_element(bytes)` is currently in the live set.
    pub fn contains(&self, bytes: &[u8]) -> bool {
        self.live_set.contains(&hash_element(bytes))
    }

    /// Returns the current rolling head hash.
    pub const fn head_hash(&self) -> Digest384 {
        self.head_hash
    }

    /// Returns the always-clean current rolling tail hash.
    pub const fn tail_hash(&self) -> Digest384 {
        self.tail_hash
    }

    /// Returns the exact number of `link(...)` hash invocations executed by the last update.
    ///
    /// Insertions perform exactly `1`; deletions perform at most `7` (`1 + QUHASH384_CLEANUP_BUDGET`).
    pub const fn link_hashes_last_update(&self) -> usize {
        self.last_link_hashes
    }

    /// Computes the $O(1)$ set commitment `root(head_hash, L, tail_hash)`.
    pub fn commitment(&self) -> Digest384 {
        root(&self.head_hash, self.slots.len() as u64, &self.tail_hash)
    }

    fn append_event(&mut self, sign: bool, element: Digest384) {
        let next_tail = link(&self.tail_hash, sign, &element);
        self.last_link_hashes = self.last_link_hashes.saturating_add(1);
        self.tail_hash = next_tail;
        self.slots.push_back(InternalEvent {
            sign,
            element,
            chain_after: next_tail,
        });
    }

    /// Inserts arbitrary element bytes (hashed via [`hash_element`]) and returns the new commitment.
    pub fn insert(&mut self, bytes: &[u8]) -> Result<Digest384, QuHash384Error> {
        self.insert_digest(hash_element(bytes))
    }

    /// Inserts a pre-hashed element digest `x` ($+x$) in exactly `1` link hash.
    pub fn insert_digest(&mut self, x: Digest384) -> Result<Digest384, QuHash384Error> {
        if self.live_set.contains(&x) {
            return Err(QuHash384Error::DuplicateElement(x));
        }
        self.last_link_hashes = 0;
        self.append_event(true, x);
        self.live_set.insert(x);
        Ok(self.commitment())
    }

    /// Removes arbitrary element bytes (hashed via [`hash_element`]) and returns the new commitment.
    pub fn remove(&mut self, bytes: &[u8]) -> Result<Digest384, QuHash384Error> {
        self.remove_digest(&hash_element(bytes))
    }

    /// Removes a pre-hashed element digest `x` ($-x$) using exact $k = \min(6, L)$ cleanup
    /// and cached `chain_after` digests (`<= 7` link hashes worst-case, `0` on pop).
    pub fn remove_digest(&mut self, x: &Digest384) -> Result<Digest384, QuHash384Error> {
        if !self.live_set.remove(x) {
            return Err(QuHash384Error::MissingElement(*x));
        }
        self.last_link_hashes = 0;
        self.append_event(false, *x);
        let entry = self.minus_counts.entry(*x).or_insert(0);
        *entry = entry.saturating_add(1);

        // Exact Paper §3 cleanup budget computed once from queue length *after* appending (-x).
        let k = QUHASH384_CLEANUP_BUDGET.min(self.slots.len());
        for _ in 0..k {
            let Some(ev) = self.slots.pop_front() else {
                break;
            };
            self.head_hash = ev.chain_after;
            if !ev.sign {
                if let Some(count) = self.minus_counts.get_mut(&ev.element) {
                    *count = count.saturating_sub(1);
                    if *count == 0 {
                        self.minus_counts.remove(&ev.element);
                    }
                }
            } else if self.minus_counts.get(&ev.element).copied().unwrap_or(0) == 0 {
                // Live (+x) with no pending (-x) in queue: rotate to tail.
                self.append_event(true, ev.element);
            }
            // Obsolete (+x) with a pending (-x) in queue is discarded cleanly.
        }

        Ok(self.commitment())
    }

    /// Produces a [`QuHash384Opening`] witnessing the current live set and queue state.
    pub fn open(&self) -> QuHash384Opening {
        QuHash384Opening {
            head_hash: self.head_hash,
            events: self
                .slots
                .iter()
                .map(|ev| QuHash384Event {
                    sign: ev.sign,
                    element: ev.element,
                })
                .collect(),
        }
    }

    /// Verifies `opening` against `commitment` per Paper §3 & Appendix A.2, returning
    /// the authenticated live set and the fully restored continuation state.
    pub fn verify(
        commitment: &Digest384,
        opening: QuHash384Opening,
    ) -> Result<(HashSet<Digest384>, Self), QuHash384Error> {
        let mut t = opening.head_hash;
        let mut slots = VecDeque::with_capacity(opening.events.len());
        let mut last_sign: HashMap<Digest384, bool> = HashMap::new();
        let mut minus_counts: HashMap<Digest384, u64> = HashMap::new();

        for ev in opening.events {
            if last_sign.get(&ev.element) == Some(&ev.sign) {
                return Err(QuHash384Error::NonAlternatingSigns(ev.element));
            }
            last_sign.insert(ev.element, ev.sign);

            if !ev.sign {
                let count = minus_counts.entry(ev.element).or_insert(0);
                *count = count.saturating_add(1);
            }

            t = link(&t, ev.sign, &ev.element);
            slots.push_back(InternalEvent {
                sign: ev.sign,
                element: ev.element,
                chain_after: t,
            });
        }

        let live_set: HashSet<Digest384> = last_sign
            .into_iter()
            .filter_map(|(elem, sign)| sign.then_some(elem))
            .collect();

        if slots.len() > live_set.len().saturating_mul(2) {
            return Err(QuHash384Error::QueueBoundExceeded {
                queue_len: slots.len(),
                live_len: live_set.len(),
            });
        }

        let computed = root(&opening.head_hash, slots.len() as u64, &t);
        if computed != *commitment {
            return Err(QuHash384Error::CommitmentMismatch);
        }

        let restored = Self {
            head_hash: opening.head_hash,
            tail_hash: t,
            slots,
            minus_counts,
            live_set: live_set.clone(),
            last_link_hashes: 0,
        };
        Ok((live_set, restored))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct XorShift64(u64);

    impl XorShift64 {
        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
    }

    fn elem(id: u64) -> Digest384 {
        hash_element(&id.to_le_bytes())
    }

    #[test]
    fn empty_single_insert_delete_and_reinsertion() {
        let mut q = QuHash384::new();
        assert!(q.is_empty());
        assert_eq!(q.len(), 0);
        assert_eq!(q.queue_len(), 0);
        assert_eq!(q.head_hash(), init_hash());
        assert_eq!(q.tail_hash(), init_hash());
        assert_eq!(q.head_hash(), q.tail_hash());

        let d0 = elem(0);
        q.insert_digest(d0).unwrap();
        assert_eq!(q.len(), 1);
        assert_eq!(q.queue_len(), 1);
        assert_eq!(q.link_hashes_last_update(), 1);
        assert!(q.contains_digest(&d0));
        assert_eq!(
            q.insert_digest(d0),
            Err(QuHash384Error::DuplicateElement(d0))
        );

        q.remove_digest(&d0).unwrap();
        assert!(q.is_empty());
        assert_eq!(q.queue_len(), 0);
        assert_eq!(q.link_hashes_last_update(), 1);
        assert!(!q.contains_digest(&d0));
        assert_eq!(
            q.remove_digest(&d0),
            Err(QuHash384Error::MissingElement(d0))
        );
        assert!(q.minus_counts.is_empty());

        // Reinsertion (+x, -x, +x) with live filler so obsolete +x, -x, and new +x coexist.
        let mut q2 = QuHash384::new();
        for i in 1..=20 {
            q2.insert_digest(elem(i)).unwrap();
        }
        q2.remove_digest(&elem(15)).unwrap();
        q2.insert_digest(elem(15)).unwrap();
        assert!(q2.contains_digest(&elem(15)));
        let c = q2.commitment();
        let (verified, restored) = QuHash384::verify(&c, q2.open()).unwrap();
        assert_eq!(verified, q2.live_set);
        assert_eq!(restored.commitment(), c);

        // Drain everything and confirm minus_counts returns to empty.
        for i in 1..=20 {
            q2.remove_digest(&elem(i)).unwrap();
        }
        assert!(q2.is_empty());
        assert_eq!(q2.queue_len(), 0);
        assert!(q2.minus_counts.is_empty());
    }

    #[test]
    fn exact_link_hash_costs_and_worst_case_seven() {
        let mut q = QuHash384::new();
        for i in 1..=7 {
            q.insert_digest(elem(i)).unwrap();
            assert_eq!(q.link_hashes_last_update(), 1);
        }
        // Deleting the 7th (tail) item appends (-, 7) and rotates all 6 preceding live items:
        // 1 + 6 = 7 link hashes (Paper §4 exact bound).
        q.remove_digest(&elem(7)).unwrap();
        assert_eq!(q.link_hashes_last_update(), 7);
        assert_eq!(q.len(), 6);
        assert_eq!(q.queue_len(), 8);
    }

    #[test]
    fn lemma1_bound_under_random_churn() {
        let mut rng = XorShift64(0x9E37_79B9_7F4A_7C15);
        let mut q = QuHash384::new();
        let mut live: Vec<Digest384> = Vec::new();
        let mut next_id = 0u64;
        let mut max_delete_hashes = 0usize;
        let mut max_ratio = 0.0f64;

        for step in 0..12_000usize {
            let do_insert = live.is_empty()
                || (step < 8_000 && (rng.next_u64() % 100) < 52)
                || (step >= 8_000 && (rng.next_u64() % 100) < 35);
            if do_insert {
                let d = elem(next_id);
                next_id += 1;
                q.insert_digest(d).unwrap();
                assert_eq!(q.link_hashes_last_update(), 1);
                live.push(d);
            } else {
                let idx = (rng.next_u64() as usize) % live.len();
                let d = live.swap_remove(idx);
                q.remove_digest(&d).unwrap();
                let cost = q.link_hashes_last_update();
                assert!(cost <= 7, "delete exceeded 7 link hashes: {cost}");
                max_delete_hashes = max_delete_hashes.max(cost);
            }
            assert!(
                q.queue_len() <= q.len().saturating_mul(2),
                "Lemma 1 violated at step {step}: L={} > 2*{}",
                q.queue_len(),
                q.len()
            );
            if !q.is_empty() {
                let ratio = q.queue_len() as f64 / q.len() as f64;
                if ratio > max_ratio {
                    max_ratio = ratio;
                }
            }
        }
        assert_eq!(max_delete_hashes, 7);
        assert!(max_ratio <= 2.0);
    }

    #[test]
    fn lemma1_bound_under_adversarial_k6_delete_after_rotate() {
        // Appendix B.2 style adversarial schedule: repeatedly delete the tail element
        // (maximizing live rotations before hitting dead events), then drain to zero.
        let mut q = QuHash384::new();
        let mut live: Vec<Digest384> = Vec::new();
        let mut next_id = 1u64;

        for _ in 0..200 {
            let d = elem(next_id);
            next_id += 1;
            q.insert_digest(d).unwrap();
            live.push(d);
        }

        // Alternate inserting a fresh tail item and deleting the tail item, forcing k=6 rotations.
        for _ in 0..400 {
            let tail = live.pop().unwrap();
            q.remove_digest(&tail).unwrap();
            assert!(q.link_hashes_last_update() <= 7);
            assert!(
                q.queue_len() <= q.len().saturating_mul(2),
                "Lemma 1 violated during delete-after-rotate: L={} > 2*{}",
                q.queue_len(),
                q.len()
            );

            let fresh = elem(next_id);
            next_id += 1;
            q.insert_digest(fresh).unwrap();
            assert_eq!(q.link_hashes_last_update(), 1);
            live.push(fresh);
            assert!(q.queue_len() <= q.len().saturating_mul(2));
        }

        // Drain all remaining elements from the tail.
        while let Some(d) = live.pop() {
            q.remove_digest(&d).unwrap();
            assert!(q.link_hashes_last_update() <= 7);
            assert!(
                q.queue_len() <= q.len().saturating_mul(2),
                "Lemma 1 violated while draining: L={} > 2*{}",
                q.queue_len(),
                q.len()
            );
        }
        assert!(q.is_empty());
        assert_eq!(q.queue_len(), 0);
        assert!(q.minus_counts.is_empty());
    }

    #[test]
    fn verify_rejects_tampered_and_malformed_openings() {
        let mut q = QuHash384::new();
        let a = elem(1);
        let b = elem(2);
        q.insert_digest(a).unwrap();
        q.insert_digest(b).unwrap();
        let c = q.commitment();
        let opening = q.open();

        // Consecutive (+a, +a) rejected.
        let mut dup_plus = opening.clone();
        dup_plus.events.push(QuHash384Event {
            sign: true,
            element: a,
        });
        assert_eq!(
            QuHash384::verify(&c, dup_plus),
            Err(QuHash384Error::NonAlternatingSigns(a))
        );

        // Consecutive (-a, -a) rejected.
        let dup_minus = QuHash384Opening {
            head_hash: init_hash(),
            events: vec![
                QuHash384Event {
                    sign: false,
                    element: a,
                },
                QuHash384Event {
                    sign: false,
                    element: a,
                },
            ],
        };
        assert_eq!(
            QuHash384::verify(&c, dup_minus),
            Err(QuHash384Error::NonAlternatingSigns(a))
        );

        // Tampered head_hash rejected.
        let mut bad_head = opening.clone();
        bad_head.head_hash[0] ^= 0x01;
        assert_eq!(
            QuHash384::verify(&c, bad_head),
            Err(QuHash384Error::CommitmentMismatch)
        );

        // Tampered event element rejected.
        let mut bad_ev = opening.clone();
        bad_ev.events[0].element[0] ^= 0x01;
        assert_eq!(
            QuHash384::verify(&c, bad_ev),
            Err(QuHash384Error::CommitmentMismatch)
        );

        // Queue bound L > 2n rejected even if commitment matches root of the malformed queue.
        let x = elem(10);
        let y = elem(20);
        let h0 = init_hash();
        let events = vec![
            QuHash384Event {
                sign: true,
                element: x,
            },
            QuHash384Event {
                sign: false,
                element: x,
            },
            QuHash384Event {
                sign: true,
                element: y,
            },
        ];
        let mut t = h0;
        for ev in &events {
            t = link(&t, ev.sign, &ev.element);
        }
        let oversized_root = root(&h0, events.len() as u64, &t);
        assert_eq!(
            QuHash384::verify(
                &oversized_root,
                QuHash384Opening {
                    head_hash: h0,
                    events,
                }
            ),
            Err(QuHash384Error::QueueBoundExceeded {
                queue_len: 3,
                live_len: 1,
            })
        );

        // Cycle / length mismatch rejected.
        let wrong_len_root = root(
            &opening.head_hash,
            (opening.events.len() + 1) as u64,
            &q.tail_hash(),
        );
        assert_eq!(
            QuHash384::verify(&wrong_len_root, opening),
            Err(QuHash384Error::CommitmentMismatch)
        );
    }

    #[test]
    fn continuation_soundness_after_verify() {
        let mut rng = XorShift64(0xD1B5_4A32_D192_ED03);
        let mut orig = QuHash384::new();
        let mut live: Vec<Digest384> = Vec::new();
        let mut next_id = 1u64;

        // Build a rich queue containing both live + and obsolete +/- pairs.
        for _ in 0..200 {
            let do_insert = live.is_empty() || (rng.next_u64() % 100) < 60;
            if do_insert {
                let d = elem(next_id);
                next_id += 1;
                orig.insert_digest(d).unwrap();
                live.push(d);
            } else {
                let idx = (rng.next_u64() as usize) % live.len();
                let d = live.swap_remove(idx);
                orig.remove_digest(&d).unwrap();
            }
        }

        let initial_commitment = orig.commitment();
        let (verified_live, mut restored) =
            QuHash384::verify(&initial_commitment, orig.open()).unwrap();
        let expected_live: HashSet<Digest384> = live.iter().copied().collect();
        assert_eq!(verified_live, expected_live);
        assert_eq!(restored.commitment(), initial_commitment);

        // Apply 500 legal random edits to both orig and restored; commitments must match every step.
        for step in 0..500usize {
            let do_insert = live.is_empty() || (rng.next_u64() % 100) < 50;
            if do_insert {
                let d = elem(next_id);
                next_id += 1;
                let c_orig = orig.insert_digest(d).unwrap();
                let c_rest = restored.insert_digest(d).unwrap();
                assert_eq!(c_orig, c_rest, "insert mismatch at step {step}");
                live.push(d);
            } else {
                let idx = (rng.next_u64() as usize) % live.len();
                let d = live.swap_remove(idx);
                let c_orig = orig.remove_digest(&d).unwrap();
                let c_rest = restored.remove_digest(&d).unwrap();
                assert_eq!(c_orig, c_rest, "remove mismatch at step {step}");
            }
            assert_eq!(orig.queue_len(), restored.queue_len());
            assert_eq!(orig.head_hash(), restored.head_hash());
            assert_eq!(orig.tail_hash(), restored.tail_hash());
            assert!(orig.queue_len() <= orig.len().saturating_mul(2));
        }
    }
}
