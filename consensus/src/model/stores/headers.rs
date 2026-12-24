//! Block headers and compact header metadata store.

use std::sync::Arc;

use borsh::{BorshDeserialize, BorshSerialize};
use jio_consensus_core::BlueWorkType;
use jio_consensus_core::header::Header;
use jio_database::access::CachedDbAccess;
use jio_database::cache::CachePolicy;
use jio_database::db::KeyValueStore;
use jio_database::errors::DbError;
use jio_database::registry::DatabaseStorePrefixes;
use jio_hashes::Hash;

use crate::model::stores::{decode_borsh, encode_borsh};

/// Lightweight header subset retained for fast DAA/timestamp/difficulty lookups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, BorshSerialize, BorshDeserialize)]
pub struct CompactHeaderData {
    /// Block DAA score.
    pub daa_score: u64,
    /// Block blue score.
    pub blue_score: u64,
    /// Block accumulated blue work.
    pub blue_work: BlueWorkType,
    /// Block timestamp in milliseconds.
    pub timestamp: u64,
    /// Compact difficulty target bits.
    pub bits: u32,
}

impl From<&Header> for CompactHeaderData {
    fn from(h: &Header) -> Self {
        Self {
            daa_score: h.daa_score,
            blue_score: h.blue_score,
            blue_work: h.blue_work,
            timestamp: h.timestamp,
            bits: h.bits,
        }
    }
}

/// Persistent + cached store for [`Header`] and [`CompactHeaderData`].
#[derive(Debug)]
pub struct DbHeadersStore<S: KeyValueStore> {
    headers: CachedDbAccess<S>,
    compact: CachedDbAccess<S>,
}

impl<S: KeyValueStore> DbHeadersStore<S> {
    /// Creates a new [`DbHeadersStore`] over `store`.
    pub fn new(store: Arc<S>, policy: CachePolicy) -> Self {
        Self {
            headers: CachedDbAccess::new(
                Arc::clone(&store),
                DatabaseStorePrefixes::Headers.into(),
                policy,
            ),
            compact: CachedDbAccess::new(
                store,
                DatabaseStorePrefixes::HeadersCompact.into(),
                policy,
            ),
        }
    }

    /// Inserts `header` and its [`CompactHeaderData`] keyed by `header.hash`.
    pub fn insert(&self, header: &Header) -> Result<(), DbError> {
        let compact = CompactHeaderData::from(header);
        self.headers
            .write(header.hash.as_ref(), &encode_borsh(header)?)?;
        self.compact
            .write(header.hash.as_ref(), &encode_borsh(&compact)?)
    }

    /// Reads the full [`Header`] for `hash`.
    pub fn get_header(&self, hash: Hash) -> Result<Option<Header>, DbError> {
        let Some(raw) = self.headers.read(hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }

    /// Reads [`CompactHeaderData`] for `hash`.
    pub fn get_compact(&self, hash: Hash) -> Result<Option<CompactHeaderData>, DbError> {
        let Some(raw) = self.compact.read(hash.as_ref())? else {
            return Ok(None);
        };
        Ok(Some(decode_borsh(&raw)?))
    }

    /// Returns `true` if `hash` exists in the headers store.
    pub fn has(&self, hash: Hash) -> Result<bool, DbError> {
        self.headers.has(hash.as_ref())
    }
}

/// Read-only header metadata accessor trait.
pub trait HeaderStoreReader {
    /// Returns the stored `daa_score` for `hash`.
    fn get_daa_score(&self, hash: Hash) -> Result<u64, DbError>;
    /// Returns the stored [`CompactHeaderData`] for `hash`.
    fn get_compact_header_data(&self, hash: Hash) -> Result<CompactHeaderData, DbError>;
    /// Returns the stored compact difficulty `bits` for `hash`.
    fn get_bits(&self, hash: Hash) -> Result<u32, DbError>;
}

impl<S: KeyValueStore> HeaderStoreReader for DbHeadersStore<S> {
    fn get_daa_score(&self, hash: Hash) -> Result<u64, DbError> {
        Ok(self.get_compact(hash)?.map_or(0, |c| c.daa_score))
    }

    fn get_compact_header_data(&self, hash: Hash) -> Result<CompactHeaderData, DbError> {
        self.get_compact(hash)?.ok_or(DbError::KeyNotFound)
    }

    fn get_bits(&self, hash: Hash) -> Result<u32, DbError> {
        Ok(self.get_compact(hash)?.ok_or(DbError::KeyNotFound)?.bits)
    }
}
