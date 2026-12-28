//! Bounded compact block header relay engine, deduplication, and bandwidth accounting.

use std::collections::{HashMap, HashSet, VecDeque};

use jio_consensus_core::header::Header;
use jio_hashes::Hash;

use crate::protocol::messages::{
    CompactHeader, CompactHeaderBatch, CompactHeaderFrameError, SHORT_PARENT_ID_BYTES,
};

/// Maximum number of recent header hashes retained for deduplication and short-ID lookup.
pub const MAX_RELAY_SEEN_HEADERS: usize = 4_096;

/// Maximum number of decoded compact headers buffered awaiting downstream processing.
pub const MAX_RELAY_INBOUND_QUEUE: usize = 256;

/// Result of ingesting a compact header relay frame.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IngestOutcome {
    /// Newly seen compact headers pushed to the inbound queue.
    pub accepted: usize,
    /// Duplicate headers ignored because they were already seen.
    pub duplicates: usize,
    /// Header hashes that require a full-header fallback request (unresolved or colliding short parent ID).
    pub request_full_headers: Vec<Hash>,
    /// Fully resolved parent vectors aligned by header hash when all short parent IDs matched uniquely.
    pub resolved_parents: Vec<(Hash, Vec<Hash>)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShortIdEntry {
    Unique(Hash),
    /// Two or more distinct hashes mapped to the same 8-byte short ID; force full-header fallback.
    Ambiguous,
}

/// Bandwidth comparison between full Borsh-encoded [`Header`] and compact wire encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BandwidthStats {
    pub full_header_bytes: usize,
    pub compact_header_bytes: usize,
    pub saved_bytes: usize,
    pub reduction_bps: u32, // basis points (e.g. 6940 = 69.40%)
}

/// Measures exact serialized byte reduction of a single compact header against Borsh [`Header`].
pub fn measure_bandwidth_reduction(
    full_header: &Header,
    compact_header: &CompactHeader,
    base_timestamp_ms: u64,
    ref_bits: u32,
) -> Result<BandwidthStats, CompactHeaderFrameError> {
    let full_bytes = borsh::to_vec(full_header)
        .map_err(|e| CompactHeaderFrameError::Io(e.to_string()))?
        .len();
    let mut compact_buf = Vec::new();
    compact_header.encode_into(&mut compact_buf, base_timestamp_ms, ref_bits)?;
    let compact_bytes = compact_buf.len();
    let saved = full_bytes.saturating_sub(compact_bytes);
    let reduction_bps = if full_bytes == 0 {
        0
    } else {
        ((saved as u64 * 10_000) / full_bytes as u64) as u32
    };
    Ok(BandwidthStats {
        full_header_bytes: full_bytes,
        compact_header_bytes: compact_bytes,
        saved_bytes: saved,
        reduction_bps,
    })
}

/// Stateful, strictly bounded compact block header relay receiver/buffer.
///
/// Tracks recent header hashes in a fixed-capacity FIFO ring for deduplication and
/// collision-safe 8-byte short parent ID resolution. Does **not** perform or alter
/// consensus validation rules; full headers/blocks must still pass consensus validation.
#[derive(Debug)]
pub struct CompactHeaderRelay {
    seen_cap: usize,
    queue_cap: usize,
    seen_order: VecDeque<Hash>,
    seen_set: HashSet<Hash>,
    short_id_index: HashMap<[u8; SHORT_PARENT_ID_BYTES], ShortIdEntry>,
    inbound_queue: VecDeque<CompactHeader>,
}

impl Default for CompactHeaderRelay {
    fn default() -> Self {
        Self::new(MAX_RELAY_SEEN_HEADERS, MAX_RELAY_INBOUND_QUEUE)
    }
}

impl CompactHeaderRelay {
    /// Creates a new relay state with explicit hard bounds on seen-history and inbound queue.
    pub fn new(seen_cap: usize, queue_cap: usize) -> Self {
        let seen_cap = seen_cap.max(1);
        let queue_cap = queue_cap.max(1);
        Self {
            seen_cap,
            queue_cap,
            seen_order: VecDeque::with_capacity(seen_cap.min(256)),
            seen_set: HashSet::with_capacity(seen_cap.min(256)),
            short_id_index: HashMap::with_capacity(seen_cap.min(256)),
            inbound_queue: VecDeque::with_capacity(queue_cap.min(64)),
        }
    }

    /// Registers a known header hash (e.g., genesis or locally validated tip) for short-ID resolution.
    pub fn remember_header(&mut self, hash: Hash) {
        if !self.seen_set.insert(hash) {
            return;
        }
        while self.seen_order.len() >= self.seen_cap {
            if let Some(evicted) = self.seen_order.pop_front() {
                self.seen_set.remove(&evicted);
                let sid = CompactHeader::short_id_for(&evicted);
                if matches!(self.short_id_index.get(&sid), Some(ShortIdEntry::Unique(h)) if *h == evicted)
                {
                    self.short_id_index.remove(&sid);
                }
            }
        }
        self.seen_order.push_back(hash);
        let sid = CompactHeader::short_id_for(&hash);
        self.short_id_index
            .entry(sid)
            .and_modify(|entry| {
                if matches!(entry, ShortIdEntry::Unique(existing) if *existing != hash) {
                    *entry = ShortIdEntry::Ambiguous;
                }
            })
            .or_insert(ShortIdEntry::Unique(hash));
    }

    /// Number of decoded compact headers currently waiting in the bounded inbound queue.
    pub fn queued_len(&self) -> usize {
        self.inbound_queue.len()
    }

    /// Number of header hashes retained in the bounded seen ring.
    pub fn seen_len(&self) -> usize {
        self.seen_set.len()
    }

    /// Pops the oldest buffered compact header for downstream processing.
    pub fn pop_next(&mut self) -> Option<CompactHeader> {
        self.inbound_queue.pop_front()
    }

    /// Validates `frame` via zero-copy parsing, deduplicates against `seen_set`, resolves
    /// short parent IDs conservatively, and buffers accepted headers up to `queue_cap`.
    pub fn ingest_frame(&mut self, frame: &[u8]) -> Result<IngestOutcome, CompactHeaderFrameError> {
        // Pre-validate the entire frame strictly with zero allocations before mutating state.
        let _ = CompactHeaderBatch::validate_frame(frame)?;

        let mut outcome = IngestOutcome::default();
        let iter = CompactHeaderBatch::iter_zero_copy(frame)?;
        for entry_res in iter {
            let entry = entry_res?;
            let hash = Hash::from_bytes(*entry.hash);
            if self.seen_set.contains(&hash) {
                outcome.duplicates += 1;
                continue;
            }
            if self.inbound_queue.len() >= self.queue_cap {
                return Err(CompactHeaderFrameError::BufferFull {
                    capacity: self.queue_cap,
                });
            }

            let mut parents = Vec::with_capacity(entry.parents.len());
            let mut missing_parent = false;
            for i in 0..entry.parents.len() {
                if let Some(full) = entry.parents.full_hash(i) {
                    parents.push(Hash::from_bytes(*full));
                } else if let Some(short_id) = entry.parents.short_id(i) {
                    match self.short_id_index.get(&short_id) {
                        Some(ShortIdEntry::Unique(parent_hash)) => parents.push(*parent_hash),
                        Some(ShortIdEntry::Ambiguous) | None => {
                            missing_parent = true;
                            break;
                        }
                    }
                } else {
                    missing_parent = true;
                    break;
                }
            }

            if missing_parent {
                outcome.request_full_headers.push(hash);
            } else {
                outcome.resolved_parents.push((hash, parents));
            }

            self.remember_header(hash);
            self.inbound_queue.push_back(entry.to_owned_compact());
            outcome.accepted += 1;
        }
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::time::Instant;

    use jio_consensus_core::BlueWorkType;
    use jio_consensus_core::constants::BLOCK_VERSION;

    use super::*;
    use crate::protocol::messages::{
        COMPACT_HEADER_MAGIC, COMPACT_HEADER_VERSION, FLAG_COMPACT_BLUE_WORK, FLAG_OMIT_BITS,
        FLAG_OMIT_PRUNING_POINT, FLAG_OMIT_VERSION, FLAG_SHORT_PARENTS, FLAG_TIMESTAMP_DELTA,
        HEADER_FRAME_PREFIX_BYTES, MAX_COMPACT_HEADER_FRAME_BYTES, MAX_COMPACT_HEADERS_PER_BATCH,
        MAX_COMPACT_PARENTS, ParentRef,
    };

    fn make_header(id: u64, parents_by_level: Vec<Vec<Hash>>, timestamp: u64, bits: u32) -> Header {
        Header::new_finalized(
            BLOCK_VERSION,
            parents_by_level,
            Hash::from_u64_word(id.wrapping_add(1_000)),
            Hash::from_u64_word(id.wrapping_add(2_000)),
            Hash::from_u64_word(id.wrapping_add(3_000)),
            timestamp,
            bits,
            id,
            id,
            BlueWorkType::from_u64(id.saturating_mul(100)),
            id,
            Hash::from_u64_word(0x5000),
        )
    }

    #[test]
    fn round_trip_and_bandwidth_reduction_1_and_16_parents() {
        let base_ts = 1_700_000_000_000_u64;
        let ref_bits = 0x207f_ffff_u32;
        let ref_pp = Hash::from_u64_word(0x5000);

        // 1-parent header
        let p1 = Hash::from_u64_word(1);
        let h1 = make_header(2, vec![vec![p1]], base_ts + 31, ref_bits);
        let c1 = CompactHeader::from_header(&h1, Some(ref_pp), false, false, true).unwrap();
        let stats1 = measure_bandwidth_reduction(&h1, &c1, base_ts, ref_bits).unwrap();
        assert!(stats1.compact_header_bytes < stats1.full_header_bytes);
        assert!(
            stats1.reduction_bps >= 5_500,
            "expected >=55% reduction, got {stats1:?}"
        );

        // 16-direct-parent header (16/32 BPS worst case)
        let parents16: Vec<Hash> = (10..26).map(Hash::from_u64_word).collect();
        let h16 = make_header(26, vec![parents16.clone()], base_ts + 62, ref_bits);
        let c16 = CompactHeader::from_header(&h16, Some(ref_pp), false, false, true).unwrap();
        let stats16 = measure_bandwidth_reduction(&h16, &c16, base_ts, ref_bits).unwrap();
        assert!(stats16.compact_header_bytes < stats16.full_header_bytes);
        assert!(
            stats16.reduction_bps >= 6_500,
            "expected >=65% reduction, got {stats16:?}"
        );

        // 16 direct + 3 superblock levels (24 total hashes)
        let h_multi = make_header(
            27,
            vec![
                parents16.clone(),
                (100..104).map(Hash::from_u64_word).collect(),
                (200..203).map(Hash::from_u64_word).collect(),
                vec![Hash::from_u64_word(300)],
            ],
            base_ts + 93,
            ref_bits,
        );
        let c_multi =
            CompactHeader::from_header(&h_multi, Some(ref_pp), false, false, true).unwrap();
        let stats_multi =
            measure_bandwidth_reduction(&h_multi, &c_multi, base_ts, ref_bits).unwrap();
        assert!(
            stats_multi.reduction_bps >= 7_500,
            "expected >=75% reduction vs multi-level header, got {stats_multi:?}"
        );

        // Verify exact wire round-trip and zero-copy decoding for the 16-parent header.
        let batch = CompactHeaderBatch {
            base_timestamp_ms: base_ts,
            ref_bits,
            headers: vec![c16.clone()],
        };
        let mut wire = Vec::new();
        batch.write_frame(&mut wire).unwrap();
        let payload = CompactHeaderBatch::read_frame_bytes(&mut Cursor::new(&wire)).unwrap();
        let mut iter = CompactHeaderBatch::iter_zero_copy(&payload).unwrap();
        let view = iter.next().unwrap().unwrap();
        assert_eq!(*view.hash, h16.hash.as_bytes());
        assert_eq!(view.version, BLOCK_VERSION);
        assert_eq!(view.timestamp_ms, base_ts + 62);
        assert_eq!(view.bits, ref_bits);
        assert_eq!(view.blue_work(), h16.blue_work);
        assert_eq!(view.parents.len(), 16);
        assert!(matches!(view.parents, ParentRef::Short(_)));
        assert_eq!(view.to_owned_compact(), c16);
        assert!(iter.next().is_none());
        assert!(iter.trailing().is_empty());
    }

    #[test]
    fn relay_32bps_batch_latency_dedup_and_collision_fallback() {
        let base_ts = 1_700_000_000_000_u64;
        let ref_bits = 0x207f_ffff_u32;
        let ref_pp = Hash::from_u64_word(0x5000);
        let mut relay = CompactHeaderRelay::default();

        let genesis = Hash::from_u64_word(1);
        relay.remember_header(genesis);

        let mut headers = Vec::with_capacity(32);
        let mut prev = genesis;
        for i in 2_u64..=33 {
            let h = make_header(i, vec![vec![prev]], base_ts + i * 31, ref_bits);
            prev = h.hash;
            headers.push(CompactHeader::from_header(&h, Some(ref_pp), false, false, true).unwrap());
        }

        let start = Instant::now();
        let payload = CompactHeaderBatch {
            base_timestamp_ms: base_ts,
            ref_bits,
            headers,
        }
        .encode()
        .unwrap();
        let out = relay.ingest_frame(&payload).unwrap();
        let elapsed = start.elapsed();

        assert_eq!(out.accepted, 32);
        assert_eq!(out.duplicates, 0);
        assert!(out.request_full_headers.is_empty());
        assert_eq!(out.resolved_parents.len(), 32);
        assert!(
            elapsed.as_millis() < 100,
            "32-header batch relay exceeded 100ms target: {elapsed:?}"
        );

        // Re-ingesting the same frame deduplicates cleanly.
        let dup_out = relay.ingest_frame(&payload).unwrap();
        assert_eq!(dup_out.accepted, 0);
        assert_eq!(dup_out.duplicates, 32);

        // Short-ID collision forces conservative full-header fallback.
        let mut collision_a = [0u8; 32];
        collision_a[..8].copy_from_slice(&[0xaa; 8]);
        collision_a[31] = 1;
        let mut collision_b = [0u8; 32];
        collision_b[..8].copy_from_slice(&[0xaa; 8]);
        collision_b[31] = 2;
        let hash_a = Hash::from_bytes(collision_a);
        let hash_b = Hash::from_bytes(collision_b);
        relay.remember_header(hash_a);
        relay.remember_header(hash_b);

        let child = make_header(99, vec![vec![hash_a]], base_ts + 500, ref_bits);
        let child_compact =
            CompactHeader::from_header(&child, Some(ref_pp), false, false, true).unwrap();
        let child_frame = CompactHeaderBatch {
            base_timestamp_ms: base_ts,
            ref_bits,
            headers: vec![child_compact],
        }
        .encode()
        .unwrap();
        let col_out = relay.ingest_frame(&child_frame).unwrap();
        assert_eq!(col_out.request_full_headers, vec![child.hash]);
        assert!(col_out.resolved_parents.is_empty());
    }

    #[test]
    fn rejects_oversized_and_truncated_frames_without_oom() {
        // Declared length exceeds MAX_COMPACT_HEADER_FRAME_BYTES.
        let too_big = ((MAX_COMPACT_HEADER_FRAME_BYTES + 1) as u32).to_le_bytes();
        let err = CompactHeaderBatch::read_frame_bytes(&mut Cursor::new(too_big)).unwrap_err();
        assert_eq!(
            err,
            CompactHeaderFrameError::FrameTooLarge {
                actual: MAX_COMPACT_HEADER_FRAME_BYTES + 1,
                max: MAX_COMPACT_HEADER_FRAME_BYTES,
            }
        );

        // u32::MAX length prefix rejected immediately without allocating.
        let u32_max = u32::MAX.to_le_bytes();
        assert!(matches!(
            CompactHeaderBatch::read_frame_bytes(&mut Cursor::new(u32_max)),
            Err(CompactHeaderFrameError::FrameTooLarge { .. })
        ));

        // Declared valid max length but empty stream -> Truncated, no OOM.
        let max_valid = (MAX_COMPACT_HEADER_FRAME_BYTES as u32).to_le_bytes();
        assert!(matches!(
            CompactHeaderBatch::read_frame_bytes(&mut Cursor::new(max_valid)),
            Err(CompactHeaderFrameError::Truncated { .. })
        ));

        // Raw slice exceeding MAX_COMPACT_HEADER_FRAME_BYTES rejected by validator.
        let huge = vec![0u8; MAX_COMPACT_HEADER_FRAME_BYTES + 1];
        assert!(matches!(
            CompactHeaderBatch::validate_frame(&huge),
            Err(CompactHeaderFrameError::FrameTooLarge { .. })
        ));

        // Too-short frame prefix.
        assert!(matches!(
            CompactHeaderBatch::validate_frame(&[0u8; HEADER_FRAME_PREFIX_BYTES - 1]),
            Err(CompactHeaderFrameError::Truncated { .. })
        ));
    }

    #[test]
    fn rejects_malformed_frames_and_bounds_violations() {
        let base_ts = 1_700_000_000_000_u64;
        let ref_bits = 0x207f_ffff_u32;

        let make_prefix = |magic: [u8; 4], ver: u8, count: u16| {
            let mut b = Vec::with_capacity(HEADER_FRAME_PREFIX_BYTES);
            b.extend_from_slice(&magic);
            b.push(ver);
            b.extend_from_slice(&base_ts.to_le_bytes());
            b.extend_from_slice(&ref_bits.to_le_bytes());
            b.extend_from_slice(&count.to_le_bytes());
            b
        };

        // Bad magic.
        assert_eq!(
            CompactHeaderBatch::validate_frame(&make_prefix(*b"BAD!", COMPACT_HEADER_VERSION, 1)),
            Err(CompactHeaderFrameError::InvalidMagic)
        );
        // Unsupported version.
        assert_eq!(
            CompactHeaderBatch::validate_frame(&make_prefix(COMPACT_HEADER_MAGIC, 99, 1)),
            Err(CompactHeaderFrameError::UnsupportedVersion(99))
        );
        // Zero batch count.
        assert_eq!(
            CompactHeaderBatch::validate_frame(&make_prefix(
                COMPACT_HEADER_MAGIC,
                COMPACT_HEADER_VERSION,
                0
            )),
            Err(CompactHeaderFrameError::InvalidBatchCount {
                count: 0,
                max: MAX_COMPACT_HEADERS_PER_BATCH,
            })
        );
        // Batch count exceeding limit.
        assert_eq!(
            CompactHeaderBatch::validate_frame(&make_prefix(
                COMPACT_HEADER_MAGIC,
                COMPACT_HEADER_VERSION,
                (MAX_COMPACT_HEADERS_PER_BATCH + 1) as u16
            )),
            Err(CompactHeaderFrameError::InvalidBatchCount {
                count: MAX_COMPACT_HEADERS_PER_BATCH + 1,
                max: MAX_COMPACT_HEADERS_PER_BATCH,
            })
        );

        // Valid single header frame, then mutate to test truncation, trailing bytes,
        // bad blue_work len, invalid parent count, and timestamp underflow.
        let h = make_header(
            5,
            vec![vec![Hash::from_u64_word(1)]],
            base_ts + 10,
            ref_bits,
        );
        let c =
            CompactHeader::from_header(&h, Some(Hash::from_u64_word(0x5000)), false, false, true)
                .unwrap();
        let valid = CompactHeaderBatch {
            base_timestamp_ms: base_ts,
            ref_bits,
            headers: vec![c],
        }
        .encode()
        .unwrap();

        // Trailing bytes rejected.
        let mut trailing = valid.clone();
        trailing.push(0x42);
        assert_eq!(
            CompactHeaderBatch::validate_frame(&trailing),
            Err(CompactHeaderFrameError::TrailingBytes { remaining: 1 })
        );

        // Truncated at every offset after prefix.
        for cut in HEADER_FRAME_PREFIX_BYTES..valid.len() {
            assert!(
                CompactHeaderBatch::validate_frame(&valid[..cut]).is_err(),
                "expected error for truncation at {cut}"
            );
        }

        // Invalid compact blue_work length (0 and 25).
        let flags = FLAG_OMIT_VERSION
            | FLAG_OMIT_PRUNING_POINT
            | FLAG_OMIT_BITS
            | FLAG_SHORT_PARENTS
            | FLAG_TIMESTAMP_DELTA
            | FLAG_COMPACT_BLUE_WORK;
        for bad_bw_len in [0_u8, 25_u8] {
            let mut f = make_prefix(COMPACT_HEADER_MAGIC, COMPACT_HEADER_VERSION, 1);
            f.push(flags);
            f.extend_from_slice(&[0u8; 32]); // hash
            f.extend_from_slice(&[0u8; 32]); // merkle
            f.extend_from_slice(&1_i32.to_le_bytes()); // delta ts
            f.extend_from_slice(&0_u64.to_le_bytes()); // nonce
            f.extend_from_slice(&0_u64.to_le_bytes()); // daa
            f.extend_from_slice(&0_u64.to_le_bytes()); // blue_score
            f.push(bad_bw_len);
            f.extend(std::iter::repeat_n(1_u8, usize::from(bad_bw_len)));
            f.push(1); // parent_count
            f.extend_from_slice(&[0u8; 8]);
            assert_eq!(
                CompactHeaderBatch::validate_frame(&f),
                Err(CompactHeaderFrameError::InvalidBlueWorkLen {
                    len: usize::from(bad_bw_len)
                })
            );
        }

        // Invalid parent counts (0 and MAX_COMPACT_PARENTS + 1).
        for bad_pc in [0_u8, (MAX_COMPACT_PARENTS + 1) as u8] {
            let mut f = make_prefix(COMPACT_HEADER_MAGIC, COMPACT_HEADER_VERSION, 1);
            f.push(flags);
            f.extend_from_slice(&[0u8; 32]);
            f.extend_from_slice(&[0u8; 32]);
            f.extend_from_slice(&1_i32.to_le_bytes());
            f.extend_from_slice(&0_u64.to_le_bytes());
            f.extend_from_slice(&0_u64.to_le_bytes());
            f.extend_from_slice(&0_u64.to_le_bytes());
            f.push(1); // bw_len
            f.push(1); // bw byte
            f.push(bad_pc);
            assert_eq!(
                CompactHeaderBatch::validate_frame(&f),
                Err(CompactHeaderFrameError::InvalidParentCount {
                    count: usize::from(bad_pc),
                    max: MAX_COMPACT_PARENTS,
                })
            );
        }

        // Inbound queue hard bound enforces BufferFull.
        let mut tiny_relay = CompactHeaderRelay::new(16, 1);
        tiny_relay.remember_header(Hash::from_u64_word(1));
        let h_a = make_header(
            10,
            vec![vec![Hash::from_u64_word(1)]],
            base_ts + 1,
            ref_bits,
        );
        let h_b = make_header(
            11,
            vec![vec![Hash::from_u64_word(1)]],
            base_ts + 2,
            ref_bits,
        );
        let two_batch = CompactHeaderBatch {
            base_timestamp_ms: base_ts,
            ref_bits,
            headers: vec![
                CompactHeader::from_header(
                    &h_a,
                    Some(Hash::from_u64_word(0x5000)),
                    false,
                    false,
                    true,
                )
                .unwrap(),
                CompactHeader::from_header(
                    &h_b,
                    Some(Hash::from_u64_word(0x5000)),
                    false,
                    false,
                    true,
                )
                .unwrap(),
            ],
        }
        .encode()
        .unwrap();
        assert_eq!(
            tiny_relay.ingest_frame(&two_batch),
            Err(CompactHeaderFrameError::BufferFull { capacity: 1 })
        );
        assert_eq!(tiny_relay.queued_len(), 1);

        // Seen ring stays strictly bounded at seen_cap.
        for i in 100_u64..150 {
            tiny_relay.remember_header(Hash::from_u64_word(i));
        }
        assert_eq!(tiny_relay.seen_len(), 16);

        // Timestamp underflow rejected.
        let mut underflow = Vec::with_capacity(HEADER_FRAME_PREFIX_BYTES + 128);
        underflow.extend_from_slice(&COMPACT_HEADER_MAGIC);
        underflow.push(COMPACT_HEADER_VERSION);
        underflow.extend_from_slice(&5_u64.to_le_bytes()); // base_ts = 5ms
        underflow.extend_from_slice(&ref_bits.to_le_bytes());
        underflow.extend_from_slice(&1_u16.to_le_bytes());
        underflow.push(flags);
        underflow.extend_from_slice(&[0u8; 32]);
        underflow.extend_from_slice(&[0u8; 32]);
        underflow.extend_from_slice(&(-10_i32).to_le_bytes()); // 5 + (-10) < 0
        underflow.extend_from_slice(&0_u64.to_le_bytes());
        underflow.extend_from_slice(&0_u64.to_le_bytes());
        underflow.extend_from_slice(&0_u64.to_le_bytes());
        underflow.push(1);
        underflow.push(1);
        underflow.push(1);
        underflow.extend_from_slice(&[0u8; 8]);
        assert_eq!(
            CompactHeaderBatch::validate_frame(&underflow),
            Err(CompactHeaderFrameError::TimestampOverflow {
                base_ms: 5,
                delta_ms: -10
            })
        );
    }
}
