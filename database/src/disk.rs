//! Crash-safe disk-backed [`KeyValueStore`] using a length-framed WAL and atomic snapshots.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use crate::db::{BatchOp, DbEntries, KeyValueStore, WriteBatch};
use crate::errors::DbError;

const OP_PUT: u8 = 1;
const OP_DELETE: u8 = 2;
const HEADER_LEN: usize = 9;
const MAX_RECORD_KEY_BYTES: usize = 1_048_576; // 1 MiB
const MAX_RECORD_VAL_BYTES: usize = 67_108_864; // 64 MiB

const SNAPSHOT_FILE: &str = "snapshot.db";
const SNAPSHOT_TMP_FILE: &str = "snapshot.db.tmp";
const WAL_FILE: &str = "wal.log";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ReplayMode {
    /// Snapshots are written atomically via temp file + rename; any truncation or corruption is fatal.
    Strict,
    /// WALs may end with an incomplete trailing record after an unclean shutdown.
    AllowTruncatedTail,
}

#[inline]
fn backend_err(err: impl std::fmt::Display) -> DbError {
    DbError::Backend(err.to_string())
}

#[cfg(unix)]
fn sync_dir(dir: &Path) -> Result<(), DbError> {
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(backend_err)
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) -> Result<(), DbError> {
    Ok(())
}

/// Thread-safe, crash-resilient disk [`KeyValueStore`] backed by an in-memory `BTreeMap`
/// synchronized to an append-only write-ahead log (`wal.log`) and periodic snapshots (`snapshot.db`).
///
/// Lock order is strictly `wal` → `entries` to guarantee WAL/memory commit order consistency.
#[derive(Debug)]
pub struct DiskStore {
    dir: PathBuf,
    entries: RwLock<BTreeMap<Vec<u8>, Vec<u8>>>,
    wal: Mutex<BufWriter<File>>,
}

impl DiskStore {
    /// Opens or initializes a [`DiskStore`] in `dir`, replaying `snapshot.db` (strictly)
    /// and any committed `wal.log` entries (tolerating an incomplete trailing record).
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, DbError> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir).map_err(backend_err)?;

        let mut map = BTreeMap::new();
        let snap_path = dir.join(SNAPSHOT_FILE);
        if snap_path.exists() {
            let file = File::open(&snap_path).map_err(backend_err)?;
            let mut reader = BufReader::new(file);
            replay_records(&mut reader, &mut map, ReplayMode::Strict)?;
        }

        let wal_path = dir.join(WAL_FILE);
        if wal_path.exists() {
            let file = File::open(&wal_path).map_err(backend_err)?;
            let mut reader = BufReader::new(file);
            replay_records(&mut reader, &mut map, ReplayMode::AllowTruncatedTail)?;
        }

        let wal_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&wal_path)
            .map_err(backend_err)?;

        Ok(Self {
            dir,
            entries: RwLock::new(map),
            wal: Mutex::new(BufWriter::new(wal_file)),
        })
    }

    /// Compacts the current state into `snapshot.db` and resets `wal.log`.
    pub fn compact(&self) -> Result<(), DbError> {
        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        wal.flush().map_err(backend_err)?;
        wal.get_ref().sync_data().map_err(backend_err)?;

        let entries = self.entries.read().map_err(|_| DbError::LockPoisoned)?;
        let tmp_path = self.dir.join(SNAPSHOT_TMP_FILE);
        let snap_path = self.dir.join(SNAPSHOT_FILE);
        {
            let tmp_file = File::create(&tmp_path).map_err(backend_err)?;
            let mut writer = BufWriter::new(tmp_file);
            for (k, v) in entries.iter() {
                write_record(&mut writer, OP_PUT, k, v)?;
            }
            writer.flush().map_err(backend_err)?;
            writer.get_ref().sync_all().map_err(backend_err)?;
        }
        drop(entries);

        fs::rename(&tmp_path, &snap_path).map_err(backend_err)?;
        sync_dir(&self.dir)?;

        let wal_path = self.dir.join(WAL_FILE);
        let new_wal = File::create(&wal_path).map_err(backend_err)?;
        new_wal.sync_all().map_err(backend_err)?;
        *wal = BufWriter::new(new_wal);
        sync_dir(&self.dir)?;
        Ok(())
    }

    fn append_and_sync_wal(wal: &mut BufWriter<File>, encoded: &[u8]) -> Result<(), DbError> {
        wal.write_all(encoded).map_err(backend_err)?;
        wal.flush().map_err(backend_err)?;
        wal.get_ref().sync_data().map_err(backend_err)
    }
}

fn encode_record(out: &mut Vec<u8>, op: u8, key: &[u8], val: &[u8]) -> Result<(), DbError> {
    let klen = u32::try_from(key.len()).map_err(|_| backend_err("key too large"))?;
    let vlen = u32::try_from(val.len()).map_err(|_| backend_err("value too large"))?;
    let mut header = [0u8; HEADER_LEN];
    header[0] = op;
    header[1..5].copy_from_slice(&klen.to_le_bytes());
    header[5..9].copy_from_slice(&vlen.to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(key);
    out.extend_from_slice(val);
    Ok(())
}

fn write_record<W: Write>(writer: &mut W, op: u8, key: &[u8], val: &[u8]) -> Result<(), DbError> {
    let klen = u32::try_from(key.len()).map_err(|_| backend_err("key too large"))?;
    let vlen = u32::try_from(val.len()).map_err(|_| backend_err("value too large"))?;
    let mut header = [0u8; HEADER_LEN];
    header[0] = op;
    header[1..5].copy_from_slice(&klen.to_le_bytes());
    header[5..9].copy_from_slice(&vlen.to_le_bytes());
    writer
        .write_all(&header)
        .and_then(|()| writer.write_all(key))
        .and_then(|()| writer.write_all(val))
        .map_err(backend_err)
}

fn read_exact_or_eof<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<bool, io::Error> {
    match reader.read_exact(buf) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e),
    }
}

fn replay_records<R: Read>(
    reader: &mut R,
    map: &mut BTreeMap<Vec<u8>, Vec<u8>>,
    mode: ReplayMode,
) -> Result<(), DbError> {
    let mut header = [0u8; HEADER_LEN];
    loop {
        if !read_exact_or_eof(reader, &mut header).map_err(backend_err)? {
            break;
        }
        let [op, k0, k1, k2, k3, v0, v1, v2, v3] = header;
        let klen = u32::from_le_bytes([k0, k1, k2, k3]) as usize;
        let vlen = u32::from_le_bytes([v0, v1, v2, v3]) as usize;
        if klen > MAX_RECORD_KEY_BYTES || vlen > MAX_RECORD_VAL_BYTES {
            return Err(backend_err(format!(
                "corrupted WAL/snapshot record size: key={klen}, val={vlen}"
            )));
        }
        let mut key = vec![0u8; klen];
        let mut val = vec![0u8; vlen];
        if let Err(err) = reader
            .read_exact(&mut key)
            .and_then(|()| reader.read_exact(&mut val))
        {
            if mode == ReplayMode::AllowTruncatedTail && err.kind() == io::ErrorKind::UnexpectedEof
            {
                break;
            }
            return Err(backend_err(err));
        }
        match op {
            OP_PUT => {
                map.insert(key, val);
            }
            OP_DELETE => {
                map.remove(&key);
            }
            other if mode == ReplayMode::Strict => {
                return Err(backend_err(format!("corrupted snapshot opcode: {other}")));
            }
            _ => break,
        }
    }
    Ok(())
}

impl KeyValueStore for DiskStore {
    fn get(&self, key: &[u8]) -> Result<Option<Vec<u8>>, DbError> {
        let guard = self.entries.read().map_err(|_| DbError::LockPoisoned)?;
        Ok(guard.get(key).cloned())
    }

    fn put(&self, key: &[u8], value: &[u8]) -> Result<(), DbError> {
        let mut encoded = Vec::with_capacity(HEADER_LEN + key.len() + value.len());
        encode_record(&mut encoded, OP_PUT, key, value)?;

        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        Self::append_and_sync_wal(&mut wal, &encoded)?;
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        guard.insert(key.to_vec(), value.to_vec());
        Ok(())
    }

    fn delete(&self, key: &[u8]) -> Result<(), DbError> {
        let mut encoded = Vec::with_capacity(HEADER_LEN + key.len());
        encode_record(&mut encoded, OP_DELETE, key, &[])?;

        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        Self::append_and_sync_wal(&mut wal, &encoded)?;
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        guard.remove(key);
        Ok(())
    }

    fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
        let ops = batch.into_ops();
        if ops.is_empty() {
            return Ok(());
        }

        // Encode the entire batch before touching the WAL so validation errors never leave partial entries.
        let estimated_len: usize = ops
            .iter()
            .map(|op| match op {
                BatchOp::Put(k, v) => HEADER_LEN + k.len() + v.len(),
                BatchOp::Delete(k) => HEADER_LEN + k.len(),
            })
            .sum();
        let mut encoded = Vec::with_capacity(estimated_len);
        for op in &ops {
            match op {
                BatchOp::Put(k, v) => encode_record(&mut encoded, OP_PUT, k, v)?,
                BatchOp::Delete(k) => encode_record(&mut encoded, OP_DELETE, k, &[])?,
            }
        }

        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        Self::append_and_sync_wal(&mut wal, &encoded)?;
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        for op in ops {
            match op {
                BatchOp::Put(k, v) => {
                    guard.insert(k, v);
                }
                BatchOp::Delete(k) => {
                    guard.remove(&k);
                }
            }
        }
        Ok(())
    }

    fn prefix_scan(&self, prefix: &[u8]) -> Result<DbEntries, DbError> {
        let guard = self.entries.read().map_err(|_| DbError::LockPoisoned)?;
        let out = guard
            .range::<[u8], _>((std::ops::Bound::Included(prefix), std::ops::Bound::Unbounded))
            .take_while(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("rusty-jio-{name}-{nanos}"))
    }

    #[test]
    fn disk_store_persists_batches_and_compacts_across_reopen() {
        let dir = temp_dir("disk-store");
        {
            let store = DiskStore::open(&dir).unwrap();
            let mut batch = WriteBatch::new();
            batch.put(b"k1".to_vec(), b"v1".to_vec());
            batch.put(b"k2".to_vec(), b"v2".to_vec());
            batch.delete(b"k1".to_vec());
            store.write_batch(batch).unwrap();
            store.put(b"k3", b"v3").unwrap();
            store.compact().unwrap();
            store.put(b"k4", b"v4").unwrap();
            assert_eq!(store.prefix_scan(b"k").unwrap().len(), 3);
        }
        {
            let reopened = DiskStore::open(&dir).unwrap();
            assert_eq!(reopened.get(b"k1").unwrap(), None);
            assert_eq!(
                reopened.get(b"k2").unwrap().as_deref(),
                Some(b"v2".as_slice())
            );
            assert_eq!(
                reopened.get(b"k3").unwrap().as_deref(),
                Some(b"v3".as_slice())
            );
            assert_eq!(
                reopened.get(b"k4").unwrap().as_deref(),
                Some(b"v4".as_slice())
            );
        }
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_store_rejects_corrupted_snapshot_and_tolerates_truncated_wal_tail() {
        let dir = temp_dir("disk-corrupt");
        fs::create_dir_all(&dir).unwrap();
        let snap_path = dir.join(SNAPSHOT_FILE);
        // Header declares 4-byte key and 4-byte value, followed by only 2 bytes.
        let mut bad_snap = vec![OP_PUT];
        bad_snap.extend_from_slice(&4u32.to_le_bytes());
        bad_snap.extend_from_slice(&4u32.to_le_bytes());
        bad_snap.extend_from_slice(b"ab");
        fs::write(&snap_path, &bad_snap).unwrap();
        assert!(DiskStore::open(&dir).is_err());

        // Valid snapshot + truncated trailing WAL record must recover cleanly.
        fs::remove_file(&snap_path).unwrap();
        let store = DiskStore::open(&dir).unwrap();
        store.put(b"ok", b"val").unwrap();
        drop(store);

        let wal_path = dir.join(WAL_FILE);
        let mut wal = OpenOptions::new().append(true).open(&wal_path).unwrap();
        wal.write_all(&bad_snap).unwrap();
        wal.sync_all().unwrap();

        let recovered = DiskStore::open(&dir).unwrap();
        assert_eq!(
            recovered.get(b"ok").unwrap().as_deref(),
            Some(b"val".as_slice())
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_store_rejects_invalid_snapshot_opcode() {
        let dir = temp_dir("disk-bad-op");
        fs::create_dir_all(&dir).unwrap();
        let mut bad_snap = vec![99u8];
        bad_snap.extend_from_slice(&0u32.to_le_bytes());
        bad_snap.extend_from_slice(&0u32.to_le_bytes());
        fs::write(dir.join(SNAPSHOT_FILE), &bad_snap).unwrap();
        assert!(DiskStore::open(&dir).is_err());
        let _ = fs::remove_dir_all(&dir);
    }
}
