//! Compact block header relay wire messages and zero-copy slice decoding.
//!
//! Designed for 16–32 BPS header propagation with strict per-frame and per-header bounds
//! to prevent memory-exhaustion DoS. Decoding into [`CompactHeaderRef`] performs zero heap
//! allocations and uses zero `unsafe` code.

use std::io::{Read, Write};

use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::BlueWorkType;
use jio_consensus_core::constants::BLOCK_VERSION;
use jio_consensus_core::header::Header;
use jio_hashes::Hash;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Four-byte frame magic identifying a compact block header relay batch.
pub const COMPACT_HEADER_MAGIC: [u8; 4] = *b"JCH1";

/// Compact header wire format version.
pub const COMPACT_HEADER_VERSION: u8 = 1;

/// Batch prefix size: `magic (4) + version (1) + base_timestamp_ms (8) + ref_bits (4) + count (2)`.
pub const HEADER_FRAME_PREFIX_BYTES: usize = 4 + 1 + 8 + 4 + 2;

/// Hard upper bound for an encoded compact header relay frame (64 KiB).
pub const MAX_COMPACT_HEADER_FRAME_BYTES: usize = 64 * 1024;

/// Maximum number of compact headers permitted in a single relay frame.
pub const MAX_COMPACT_HEADERS_PER_BATCH: usize = 128;

/// Maximum number of direct parents permitted per compact header (matches 16/32 BPS limit).
pub const MAX_COMPACT_PARENTS: usize = 16;

/// Byte length of a truncated short parent ID.
pub const SHORT_PARENT_ID_BYTES: usize = 8;

/// Maximum encoded byte length of a single compact header (all fields full, 16 full parents).
pub const MAX_COMPACT_HEADER_BYTES: usize =
    1 + 32 + 2 + 32 + 32 + 32 + 32 + 8 + 4 + 8 + 8 + 8 + 1 + 24 + 1 + MAX_COMPACT_PARENTS * 32;

/// Initial buffer allocation cap when reading an untrusted length-prefixed frame.
const INITIAL_READ_CAP: usize = 4 * 1024;

/// Flag: `version` is omitted and defaults to [`BLOCK_VERSION`].
pub const FLAG_OMIT_VERSION: u8 = 1 << 0;
/// Flag: `pruning_point` is omitted and defaults to the peer's active pruning point.
pub const FLAG_OMIT_PRUNING_POINT: u8 = 1 << 1;
/// Flag: `bits` is omitted and defaults to the batch `ref_bits`.
pub const FLAG_OMIT_BITS: u8 = 1 << 2;
/// Flag: direct parents are encoded as 8-byte short IDs instead of 32-byte full hashes.
pub const FLAG_SHORT_PARENTS: u8 = 1 << 3;
/// Flag: `utxo_commitment` (32 B) is present.
pub const FLAG_HAS_UTXO_COMMITMENT: u8 = 1 << 4;
/// Flag: `accepted_id_merkle_root` (32 B) is present.
pub const FLAG_HAS_ACCEPTED_ID_ROOT: u8 = 1 << 5;
/// Flag: `timestamp` is encoded as an `i32` millisecond delta from `base_timestamp_ms`.
pub const FLAG_TIMESTAMP_DELTA: u8 = 1 << 6;
/// Flag: `blue_work` is encoded as `len (1 B) + little-endian prefix` instead of 24 B.
pub const FLAG_COMPACT_BLUE_WORK: u8 = 1 << 7;

/// Errors returned while decoding or validating compact block header relay frames.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CompactHeaderFrameError {
    #[error("i/o error: {0}")]
    Io(String),
    #[error("compact header frame length {actual} exceeds maximum {max}")]
    FrameTooLarge { actual: usize, max: usize },
    #[error("compact header frame truncated: need {needed} bytes, have {available}")]
    Truncated { needed: usize, available: usize },
    #[error("invalid compact header magic")]
    InvalidMagic,
    #[error("unsupported compact header version {0}")]
    UnsupportedVersion(u8),
    #[error("invalid batch count {count} (allowed 1..={max})")]
    InvalidBatchCount { count: usize, max: usize },
    #[error("invalid parent count {count} (allowed 1..={max})")]
    InvalidParentCount { count: usize, max: usize },
    #[error("invalid compact blue_work length {len} (allowed 1..=24)")]
    InvalidBlueWorkLen { len: usize },
    #[error("timestamp delta overflow from base {base_ms} by {delta_ms}")]
    TimestampOverflow { base_ms: u64, delta_ms: i32 },
    #[error("compact header trailing unconsumed bytes: {remaining}")]
    TrailingBytes { remaining: usize },
    #[error("compact header single-entry size {actual} exceeds maximum {max}")]
    HeaderTooLarge { actual: usize, max: usize },
    #[error("relay inbound buffer full (capacity {capacity})")]
    BufferFull { capacity: usize },
    #[error("header reconstruction missing fields or unresolved parent short ID")]
    IncompleteHeader,
}

impl From<std::io::Error> for CompactHeaderFrameError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// Zero-copy borrowed parent identifier slice within a compact header frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParentRef<'a> {
    /// Truncated 8-byte parent ID slices (resolved against the peer's recent-header ring).
    Short(&'a [u8]),
    /// Full 32-byte parent hash slices.
    Full(&'a [u8]),
}

impl<'a> ParentRef<'a> {
    /// Number of parent entries encoded in this slice.
    pub fn len(&self) -> usize {
        match self {
            Self::Short(bytes) => bytes.len() / SHORT_PARENT_ID_BYTES,
            Self::Full(bytes) => bytes.len() / 32,
        }
    }

    /// Returns `true` when zero parent entries are present.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the `idx`-th short ID (if short) without allocating.
    pub fn short_id(&self, idx: usize) -> Option<[u8; SHORT_PARENT_ID_BYTES]> {
        match self {
            Self::Short(bytes) => {
                let start = idx.checked_mul(SHORT_PARENT_ID_BYTES)?;
                let slice = bytes.get(start..start + SHORT_PARENT_ID_BYTES)?;
                let mut out = [0u8; SHORT_PARENT_ID_BYTES];
                out.copy_from_slice(slice);
                Some(out)
            }
            Self::Full(bytes) => {
                let start = idx.checked_mul(32)?;
                let slice = bytes.get(start..start + SHORT_PARENT_ID_BYTES)?;
                let mut out = [0u8; SHORT_PARENT_ID_BYTES];
                out.copy_from_slice(slice);
                Some(out)
            }
        }
    }

    /// Returns the `idx`-th full 32-byte parent hash (only when full parents are present).
    pub fn full_hash(&self, idx: usize) -> Option<&'a [u8; 32]> {
        match self {
            Self::Full(bytes) => {
                let start = idx.checked_mul(32)?;
                bytes.get(start..start + 32)?.try_into().ok()
            }
            Self::Short(_) => None,
        }
    }
}

/// Zero-copy borrowed view over a single compact header inside a wire frame buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompactHeaderRef<'a> {
    pub flags: u8,
    pub hash: &'a [u8; 32],
    pub version: u16,
    pub hash_merkle_root: &'a [u8; 32],
    pub accepted_id_merkle_root: Option<&'a [u8; 32]>,
    pub utxo_commitment: Option<&'a [u8; 32]>,
    pub pruning_point: Option<&'a [u8; 32]>,
    pub timestamp_ms: u64,
    pub bits: u32,
    pub nonce: u64,
    pub daa_score: u64,
    pub blue_score: u64,
    /// Little-endian encoded `blue_work` bytes (`1..=24` bytes).
    pub blue_work_le: &'a [u8],
    pub parents: ParentRef<'a>,
}

impl<'a> CompactHeaderRef<'a> {
    /// Decodes `blue_work_le` into a [`BlueWorkType`] (`Uint192`).
    pub fn blue_work(&self) -> BlueWorkType {
        let mut raw = [0u8; 24];
        let copy_len = self.blue_work_le.len().min(24);
        raw[..copy_len].copy_from_slice(&self.blue_work_le[..copy_len]);
        BlueWorkType::from_le_bytes(raw)
    }

    /// Converts this zero-copy view into an owned [`CompactHeader`].
    pub fn to_owned_compact(&self) -> CompactHeader {
        let parent_short_ids = match self.parents {
            ParentRef::Short(_) => (0..self.parents.len())
                .filter_map(|i| self.parents.short_id(i))
                .collect(),
            ParentRef::Full(_) => Vec::new(),
        };
        let parent_hashes = match self.parents {
            ParentRef::Full(_) => (0..self.parents.len())
                .filter_map(|i| self.parents.full_hash(i).copied().map(Hash::from_bytes))
                .collect(),
            ParentRef::Short(_) => Vec::new(),
        };
        CompactHeader {
            hash: Hash::from_bytes(*self.hash),
            version: self.version,
            hash_merkle_root: Hash::from_bytes(*self.hash_merkle_root),
            accepted_id_merkle_root: self.accepted_id_merkle_root.copied().map(Hash::from_bytes),
            utxo_commitment: self.utxo_commitment.copied().map(Hash::from_bytes),
            pruning_point: self.pruning_point.copied().map(Hash::from_bytes),
            timestamp_ms: self.timestamp_ms,
            bits: self.bits,
            nonce: self.nonce,
            daa_score: self.daa_score,
            blue_score: self.blue_score,
            blue_work: self.blue_work(),
            parent_short_ids,
            parent_hashes,
        }
    }
}

/// Owned compact block header representation used for encoding and outbound relay messages.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, BorshSerialize, BorshDeserialize)]
pub struct CompactHeader {
    pub hash: Hash,
    pub version: u16,
    pub hash_merkle_root: Hash,
    pub accepted_id_merkle_root: Option<Hash>,
    pub utxo_commitment: Option<Hash>,
    pub pruning_point: Option<Hash>,
    pub timestamp_ms: u64,
    pub bits: u32,
    pub nonce: u64,
    pub daa_score: u64,
    pub blue_score: u64,
    pub blue_work: BlueWorkType,
    /// 8-byte truncated direct parent IDs (preferred on the wire).
    pub parent_short_ids: Vec<[u8; SHORT_PARENT_ID_BYTES]>,
    /// Full 32-byte direct parent hashes (used only when short IDs cannot be used).
    pub parent_hashes: Vec<Hash>,
}

impl CompactHeader {
    /// Extracts the 8-byte short parent ID for a full block hash.
    pub fn short_id_for(hash: &Hash) -> [u8; SHORT_PARENT_ID_BYTES] {
        let mut out = [0u8; SHORT_PARENT_ID_BYTES];
        out.copy_from_slice(&hash.as_bytes()[..SHORT_PARENT_ID_BYTES]);
        out
    }

    /// Builds a compact header from a full [`Header`] using short parent IDs and optional
    /// context elision (`ref_pruning_point`). For header-preview relay, `include_utxo_commitment`
    /// and `include_accepted_id_root` can be set `false` (peers request the full block/header
    /// before consensus insertion).
    pub fn from_header(
        header: &Header,
        ref_pruning_point: Option<Hash>,
        include_utxo_commitment: bool,
        include_accepted_id_root: bool,
        use_short_parents: bool,
    ) -> Result<Self, CompactHeaderFrameError> {
        let parents = header.direct_parents();
        if parents.is_empty() || parents.len() > MAX_COMPACT_PARENTS {
            return Err(CompactHeaderFrameError::InvalidParentCount {
                count: parents.len(),
                max: MAX_COMPACT_PARENTS,
            });
        }
        let pruning_point = if ref_pruning_point == Some(header.pruning_point) {
            None
        } else {
            Some(header.pruning_point)
        };
        let (parent_short_ids, parent_hashes) = if use_short_parents {
            (parents.iter().map(Self::short_id_for).collect(), Vec::new())
        } else {
            (Vec::new(), parents.to_vec())
        };
        Ok(Self {
            hash: header.hash,
            version: header.version,
            hash_merkle_root: header.hash_merkle_root,
            accepted_id_merkle_root: include_accepted_id_root
                .then_some(header.accepted_id_merkle_root),
            utxo_commitment: include_utxo_commitment.then_some(header.utxo_commitment),
            pruning_point,
            timestamp_ms: header.timestamp,
            bits: header.bits,
            nonce: header.nonce,
            daa_score: header.daa_score,
            blue_score: header.blue_score,
            blue_work: header.blue_work,
            parent_short_ids,
            parent_hashes,
        })
    }

    /// Encodes a single compact header into `out` relative to `(base_timestamp_ms, ref_bits)`.
    pub fn encode_into(
        &self,
        out: &mut Vec<u8>,
        base_timestamp_ms: u64,
        ref_bits: u32,
    ) -> Result<(), CompactHeaderFrameError> {
        let use_short = !self.parent_short_ids.is_empty();
        let parent_count = if use_short {
            self.parent_short_ids.len()
        } else {
            self.parent_hashes.len()
        };
        if parent_count == 0 || parent_count > MAX_COMPACT_PARENTS {
            return Err(CompactHeaderFrameError::InvalidParentCount {
                count: parent_count,
                max: MAX_COMPACT_PARENTS,
            });
        }

        let start_len = out.len();
        let mut flags = 0_u8;
        if self.version == BLOCK_VERSION {
            flags |= FLAG_OMIT_VERSION;
        }
        if self.pruning_point.is_none() {
            flags |= FLAG_OMIT_PRUNING_POINT;
        }
        if self.bits == ref_bits {
            flags |= FLAG_OMIT_BITS;
        }
        if use_short {
            flags |= FLAG_SHORT_PARENTS;
        }
        if self.utxo_commitment.is_some() {
            flags |= FLAG_HAS_UTXO_COMMITMENT;
        }
        if self.accepted_id_merkle_root.is_some() {
            flags |= FLAG_HAS_ACCEPTED_ID_ROOT;
        }
        let delta_i32 = i128::from(self.timestamp_ms)
            .checked_sub(i128::from(base_timestamp_ms))
            .and_then(|d| i32::try_from(d).ok());
        if delta_i32.is_some() {
            flags |= FLAG_TIMESTAMP_DELTA;
        }
        let bw_bytes = self.blue_work.to_le_bytes();
        let bw_compact_len = bw_bytes
            .iter()
            .rposition(|&b| b != 0)
            .map_or(1, |idx| idx + 1);
        let use_compact_bw = bw_compact_len < bw_bytes.len();
        if use_compact_bw {
            flags |= FLAG_COMPACT_BLUE_WORK;
        }

        out.push(flags);
        out.extend_from_slice(&self.hash.as_bytes());
        if flags & FLAG_OMIT_VERSION == 0 {
            out.extend_from_slice(&self.version.to_le_bytes());
        }
        out.extend_from_slice(&self.hash_merkle_root.as_bytes());
        if let Some(root) = self.accepted_id_merkle_root {
            out.extend_from_slice(&root.as_bytes());
        }
        if let Some(commit) = self.utxo_commitment {
            out.extend_from_slice(&commit.as_bytes());
        }
        if let Some(pp) = self.pruning_point {
            out.extend_from_slice(&pp.as_bytes());
        }
        if let Some(delta) = delta_i32 {
            out.extend_from_slice(&delta.to_le_bytes());
        } else {
            out.extend_from_slice(&self.timestamp_ms.to_le_bytes());
        }
        if flags & FLAG_OMIT_BITS == 0 {
            out.extend_from_slice(&self.bits.to_le_bytes());
        }
        out.extend_from_slice(&self.nonce.to_le_bytes());
        out.extend_from_slice(&self.daa_score.to_le_bytes());
        out.extend_from_slice(&self.blue_score.to_le_bytes());
        if use_compact_bw {
            out.push(bw_compact_len as u8);
            out.extend_from_slice(&bw_bytes[..bw_compact_len]);
        } else {
            out.extend_from_slice(&bw_bytes);
        }
        out.push(parent_count as u8);
        if use_short {
            for short_id in &self.parent_short_ids {
                out.extend_from_slice(short_id);
            }
        } else {
            for parent in &self.parent_hashes {
                out.extend_from_slice(&parent.as_bytes());
            }
        }

        let encoded_len = out.len() - start_len;
        if encoded_len > MAX_COMPACT_HEADER_BYTES {
            out.truncate(start_len);
            return Err(CompactHeaderFrameError::HeaderTooLarge {
                actual: encoded_len,
                max: MAX_COMPACT_HEADER_BYTES,
            });
        }
        Ok(())
    }

    /// Reconstructs a full [`Header`] when all optional fields and parent hashes are available
    /// (does not bypass or alter consensus validation).
    pub fn try_into_full_header(
        &self,
        ref_pruning_point: Option<Hash>,
        resolved_parents: Vec<Hash>,
    ) -> Result<Header, CompactHeaderFrameError> {
        let accepted_id_merkle_root = self
            .accepted_id_merkle_root
            .ok_or(CompactHeaderFrameError::IncompleteHeader)?;
        let utxo_commitment = self
            .utxo_commitment
            .ok_or(CompactHeaderFrameError::IncompleteHeader)?;
        let pruning_point = self
            .pruning_point
            .or(ref_pruning_point)
            .ok_or(CompactHeaderFrameError::IncompleteHeader)?;
        if resolved_parents.is_empty() || resolved_parents.len() > MAX_COMPACT_PARENTS {
            return Err(CompactHeaderFrameError::InvalidParentCount {
                count: resolved_parents.len(),
                max: MAX_COMPACT_PARENTS,
            });
        }
        Ok(Header {
            hash: self.hash,
            version: self.version,
            parents_by_level: vec![resolved_parents],
            hash_merkle_root: self.hash_merkle_root,
            accepted_id_merkle_root,
            utxo_commitment,
            timestamp: self.timestamp_ms,
            bits: self.bits,
            nonce: self.nonce,
            daa_score: self.daa_score,
            blue_work: self.blue_work,
            blue_score: self.blue_score,
            pruning_point,
        })
    }
}

/// Bounded batch of compact headers with shared batch reference context.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompactHeaderBatch {
    pub base_timestamp_ms: u64,
    pub ref_bits: u32,
    pub headers: Vec<CompactHeader>,
}

impl CompactHeaderBatch {
    /// Encodes this batch into a bounded wire payload (without outer TCP length prefix).
    pub fn encode(&self) -> Result<Vec<u8>, CompactHeaderFrameError> {
        let count = self.headers.len();
        if count == 0 || count > MAX_COMPACT_HEADERS_PER_BATCH {
            return Err(CompactHeaderFrameError::InvalidBatchCount {
                count,
                max: MAX_COMPACT_HEADERS_PER_BATCH,
            });
        }
        let mut out = Vec::with_capacity(HEADER_FRAME_PREFIX_BYTES + count * 128);
        out.extend_from_slice(&COMPACT_HEADER_MAGIC);
        out.push(COMPACT_HEADER_VERSION);
        out.extend_from_slice(&self.base_timestamp_ms.to_le_bytes());
        out.extend_from_slice(&self.ref_bits.to_le_bytes());
        out.extend_from_slice(&(count as u16).to_le_bytes());
        for header in &self.headers {
            header.encode_into(&mut out, self.base_timestamp_ms, self.ref_bits)?;
            if out.len() > MAX_COMPACT_HEADER_FRAME_BYTES {
                return Err(CompactHeaderFrameError::FrameTooLarge {
                    actual: out.len(),
                    max: MAX_COMPACT_HEADER_FRAME_BYTES,
                });
            }
        }
        Ok(out)
    }

    /// Writes a 4-byte length-prefixed compact header frame to `writer`.
    pub fn write_frame<W: Write>(&self, writer: &mut W) -> Result<usize, CompactHeaderFrameError> {
        let payload = self.encode()?;
        let len = u32::try_from(payload.len()).map_err(|_| {
            CompactHeaderFrameError::FrameTooLarge {
                actual: payload.len(),
                max: MAX_COMPACT_HEADER_FRAME_BYTES,
            }
        })?;
        writer.write_all(&len.to_le_bytes())?;
        writer.write_all(&payload)?;
        writer.flush()?;
        Ok(4 + payload.len())
    }

    /// Reads a strictly bounded length-prefixed compact header payload from `reader`
    /// without pre-allocating untrusted lengths.
    pub fn read_frame_bytes<R: Read>(reader: &mut R) -> Result<Vec<u8>, CompactHeaderFrameError> {
        let mut len_buf = [0u8; 4];
        reader.read_exact(&mut len_buf)?;
        let len = u32::from_le_bytes(len_buf) as usize;
        if len > MAX_COMPACT_HEADER_FRAME_BYTES {
            return Err(CompactHeaderFrameError::FrameTooLarge {
                actual: len,
                max: MAX_COMPACT_HEADER_FRAME_BYTES,
            });
        }
        if len < HEADER_FRAME_PREFIX_BYTES {
            return Err(CompactHeaderFrameError::Truncated {
                needed: HEADER_FRAME_PREFIX_BYTES,
                available: len,
            });
        }
        let mut buf = Vec::with_capacity(len.min(INITIAL_READ_CAP));
        let read = reader.by_ref().take(len as u64).read_to_end(&mut buf)?;
        if read != len {
            return Err(CompactHeaderFrameError::Truncated {
                needed: len,
                available: read,
            });
        }
        Ok(buf)
    }

    /// Returns a zero-copy iterator over borrowed [`CompactHeaderRef`] entries inside `frame`.
    pub fn iter_zero_copy<'a>(
        frame: &'a [u8],
    ) -> Result<CompactHeaderBatchIter<'a>, CompactHeaderFrameError> {
        if frame.len() > MAX_COMPACT_HEADER_FRAME_BYTES {
            return Err(CompactHeaderFrameError::FrameTooLarge {
                actual: frame.len(),
                max: MAX_COMPACT_HEADER_FRAME_BYTES,
            });
        }
        if frame.len() < HEADER_FRAME_PREFIX_BYTES {
            return Err(CompactHeaderFrameError::Truncated {
                needed: HEADER_FRAME_PREFIX_BYTES,
                available: frame.len(),
            });
        }
        if frame[0..4] != COMPACT_HEADER_MAGIC {
            return Err(CompactHeaderFrameError::InvalidMagic);
        }
        let version = frame[4];
        if version != COMPACT_HEADER_VERSION {
            return Err(CompactHeaderFrameError::UnsupportedVersion(version));
        }
        let base_timestamp_ms =
            u64::from_le_bytes(frame[5..13].try_into().expect("fixed 8-byte slice"));
        let ref_bits = u32::from_le_bytes(frame[13..17].try_into().expect("fixed 4-byte slice"));
        let count =
            usize::from(u16::from_le_bytes(frame[17..19].try_into().expect("fixed 2-byte slice")));
        if count == 0 || count > MAX_COMPACT_HEADERS_PER_BATCH {
            return Err(CompactHeaderFrameError::InvalidBatchCount {
                count,
                max: MAX_COMPACT_HEADERS_PER_BATCH,
            });
        }
        Ok(CompactHeaderBatchIter {
            rest: &frame[HEADER_FRAME_PREFIX_BYTES..],
            base_timestamp_ms,
            ref_bits,
            remaining: count,
            failed: false,
        })
    }

    /// Fully validates a raw compact frame using zero-copy parsing and rejects trailing bytes.
    pub fn validate_frame(frame: &[u8]) -> Result<(u64, u32, usize), CompactHeaderFrameError> {
        let mut iter = Self::iter_zero_copy(frame)?;
        let base_ts = iter.base_timestamp_ms;
        let ref_bits = iter.ref_bits;
        let mut count = 0_usize;
        for entry in &mut iter {
            let _ = entry?;
            count += 1;
        }
        if !iter.rest.is_empty() {
            return Err(CompactHeaderFrameError::TrailingBytes {
                remaining: iter.rest.len(),
            });
        }
        Ok((base_ts, ref_bits, count))
    }
}

/// Zero-copy forward iterator yielding [`CompactHeaderRef`] views directly over frame bytes.
pub struct CompactHeaderBatchIter<'a> {
    rest: &'a [u8],
    pub base_timestamp_ms: u64,
    pub ref_bits: u32,
    remaining: usize,
    failed: bool,
}

impl<'a> CompactHeaderBatchIter<'a> {
    /// Unconsumed trailing bytes remaining after iteration finishes.
    pub fn trailing(&self) -> &'a [u8] {
        self.rest
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], CompactHeaderFrameError> {
        if self.rest.len() < n {
            return Err(CompactHeaderFrameError::Truncated {
                needed: n,
                available: self.rest.len(),
            });
        }
        let (head, tail) = self.rest.split_at(n);
        self.rest = tail;
        Ok(head)
    }

    fn take_32(&mut self) -> Result<&'a [u8; 32], CompactHeaderFrameError> {
        let slice = self.take(32)?;
        slice
            .try_into()
            .map_err(|_| CompactHeaderFrameError::Truncated {
                needed: 32,
                available: slice.len(),
            })
    }

    fn parse_one(&mut self) -> Result<CompactHeaderRef<'a>, CompactHeaderFrameError> {
        let start_len = self.rest.len();
        let flags = self.take(1)?[0];
        let hash = self.take_32()?;
        let version = if flags & FLAG_OMIT_VERSION != 0 {
            BLOCK_VERSION
        } else {
            let b = self.take(2)?;
            u16::from_le_bytes([b[0], b[1]])
        };
        let hash_merkle_root = self.take_32()?;
        let accepted_id_merkle_root = if flags & FLAG_HAS_ACCEPTED_ID_ROOT != 0 {
            Some(self.take_32()?)
        } else {
            None
        };
        let utxo_commitment = if flags & FLAG_HAS_UTXO_COMMITMENT != 0 {
            Some(self.take_32()?)
        } else {
            None
        };
        let pruning_point = if flags & FLAG_OMIT_PRUNING_POINT != 0 {
            None
        } else {
            Some(self.take_32()?)
        };
        let timestamp_ms = if flags & FLAG_TIMESTAMP_DELTA != 0 {
            let b = self.take(4)?;
            let delta = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let sum = i128::from(self.base_timestamp_ms) + i128::from(delta);
            u64::try_from(sum).map_err(|_| CompactHeaderFrameError::TimestampOverflow {
                base_ms: self.base_timestamp_ms,
                delta_ms: delta,
            })?
        } else {
            let b = self.take(8)?;
            u64::from_le_bytes(b.try_into().expect("fixed 8-byte slice"))
        };
        let bits = if flags & FLAG_OMIT_BITS != 0 {
            self.ref_bits
        } else {
            let b = self.take(4)?;
            u32::from_le_bytes(b.try_into().expect("fixed 4-byte slice"))
        };
        let nonce_b = self.take(8)?;
        let nonce = u64::from_le_bytes(nonce_b.try_into().expect("fixed 8-byte slice"));
        let daa_b = self.take(8)?;
        let daa_score = u64::from_le_bytes(daa_b.try_into().expect("fixed 8-byte slice"));
        let blue_b = self.take(8)?;
        let blue_score = u64::from_le_bytes(blue_b.try_into().expect("fixed 8-byte slice"));
        let blue_work_le = if flags & FLAG_COMPACT_BLUE_WORK != 0 {
            let bw_len = usize::from(self.take(1)?[0]);
            if bw_len == 0 || bw_len > 24 {
                return Err(CompactHeaderFrameError::InvalidBlueWorkLen { len: bw_len });
            }
            self.take(bw_len)?
        } else {
            self.take(24)?
        };
        let parent_count = usize::from(self.take(1)?[0]);
        if parent_count == 0 || parent_count > MAX_COMPACT_PARENTS {
            return Err(CompactHeaderFrameError::InvalidParentCount {
                count: parent_count,
                max: MAX_COMPACT_PARENTS,
            });
        }
        let parents = if flags & FLAG_SHORT_PARENTS != 0 {
            let needed = parent_count
                .checked_mul(SHORT_PARENT_ID_BYTES)
                .ok_or(CompactHeaderFrameError::InvalidParentCount {
                    count: parent_count,
                    max: MAX_COMPACT_PARENTS,
                })?;
            ParentRef::Short(self.take(needed)?)
        } else {
            let needed = parent_count
                .checked_mul(32)
                .ok_or(CompactHeaderFrameError::InvalidParentCount {
                    count: parent_count,
                    max: MAX_COMPACT_PARENTS,
                })?;
            ParentRef::Full(self.take(needed)?)
        };
        let consumed = start_len - self.rest.len();
        if consumed > MAX_COMPACT_HEADER_BYTES {
            return Err(CompactHeaderFrameError::HeaderTooLarge {
                actual: consumed,
                max: MAX_COMPACT_HEADER_BYTES,
            });
        }
        Ok(CompactHeaderRef {
            flags,
            hash,
            version,
            hash_merkle_root,
            accepted_id_merkle_root,
            utxo_commitment,
            pruning_point,
            timestamp_ms,
            bits,
            nonce,
            daa_score,
            blue_score,
            blue_work_le,
            parents,
        })
    }
}

impl<'a> Iterator for CompactHeaderBatchIter<'a> {
    type Item = Result<CompactHeaderRef<'a>, CompactHeaderFrameError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.remaining == 0 {
            return None;
        }
        self.remaining -= 1;
        match self.parse_one() {
            Ok(item) => Some(Ok(item)),
            Err(err) => {
                self.failed = true;
                Some(Err(err))
            }
        }
    }
}

/// Top-level compact block header relay message types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompactHeaderRelayMessage {
    /// Relayed compact header batch (encoded with [`CompactHeaderBatch::encode`]).
    CompactHeaders(CompactHeaderBatch),
    /// Fallback request asking the peer for full [`Header`] objects when short parent IDs
    /// cannot be resolved or optional commitments are needed prior to consensus validation.
    RequestFullHeaders { hashes: Vec<Hash> },
}
