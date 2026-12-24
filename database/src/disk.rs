//! Crash-safe disk-backed [`KeyValueStore`] using a length-framed WAL and atomic snapshots.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

use crate::db::{BatchOp, DbEntries, KeyValueStore, WriteBatch};
use crate::errors::DbError;

const OP_PUT: u8 = 1;
const OP_DELETE: u8 = 2;

/// Thread-safe, crash-resilient disk [`KeyValueStore`] backed by an in-memory `BTreeMap`
/// synchronized to an append-only write-ahead log (`wal.log`) and periodic snapshots (`snapshot.db`).
#[derive(Debug)]
pub struct DiskStore {
    dir: PathBuf,
    entries: RwLock<BTreeMap<Vec<u8>, Vec<u8>>>,
    wal: Mutex<BufWriter<File>>,
}

impl DiskStore {
    /// Opens or initializes a [`DiskStore`] in `dir`, replaying any committed WAL entries.
    pub fn open(dir: impl AsRef<Path>) -> Result<Self, DbError> {
        let dir = dir.as_ref().to_path_buf();
        fs::create_dir_all(&dir).map_err(|e| DbError::Backend(e.to_string()))?;

        let mut map = BTreeMap::new();
        let snap_path = dir.join("snapshot.db");
        if snap_path.exists() {
            let file = File::open(&snap_path).map_err(|e| DbError::Backend(e.to_string()))?;
            let mut reader = BufReader::new(file);
            replay_records(&mut reader, &mut map)?;
        }

        let wal_path = dir.join("wal.log");
        if wal_path.exists() {
            let file = File::open(&wal_path).map_err(|e| DbError::Backend(e.to_string()))?;
            let mut reader = BufReader::new(file);
            replay_records(&mut reader, &mut map)?;
        }

        let wal_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&wal_path)
            .map_err(|e| DbError::Backend(e.to_string()))?;

        Ok(Self {
            dir,
            entries: RwLock::new(map),
            wal: Mutex::new(BufWriter::new(wal_file)),
        })
    }

    /// Compacts the current state into `snapshot.db` and resets `wal.log`.
    pub fn compact(&self) -> Result<(), DbError> {
        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        wal.flush().map_err(|e| DbError::Backend(e.to_string()))?;

        let entries = self.entries.read().map_err(|_| DbError::LockPoisoned)?;
        let tmp_path = self.dir.join("snapshot.db.tmp");
        let snap_path = self.dir.join("snapshot.db");
        {
            let tmp_file = File::create(&tmp_path).map_err(|e| DbError::Backend(e.to_string()))?;
            let mut writer = BufWriter::new(tmp_file);
            for (k, v) in entries.iter() {
                write_record(&mut writer, OP_PUT, k, v)?;
            }
            writer
                .flush()
                .map_err(|e| DbError::Backend(e.to_string()))?;
            writer
                .get_ref()
                .sync_all()
                .map_err(|e| DbError::Backend(e.to_string()))?;
        }
        fs::rename(&tmp_path, &snap_path).map_err(|e| DbError::Backend(e.to_string()))?;

        let wal_path = self.dir.join("wal.log");
        let new_wal = File::create(&wal_path).map_err(|e| DbError::Backend(e.to_string()))?;
        *wal = BufWriter::new(new_wal);
        Ok(())
    }
}

fn write_record<W: Write>(writer: &mut W, op: u8, key: &[u8], val: &[u8]) -> Result<(), DbError> {
    let klen = u32::try_from(key.len()).map_err(|_| DbError::Backend("key too large".into()))?;
    let vlen = u32::try_from(val.len()).map_err(|_| DbError::Backend("value too large".into()))?;
    writer
        .write_all(&[op])
        .and_then(|()| writer.write_all(&klen.to_le_bytes()))
        .and_then(|()| writer.write_all(&vlen.to_le_bytes()))
        .and_then(|()| writer.write_all(key))
        .and_then(|()| writer.write_all(val))
        .map_err(|e| DbError::Backend(e.to_string()))
}

fn replay_records<R: Read>(
    reader: &mut R,
    map: &mut BTreeMap<Vec<u8>, Vec<u8>>,
) -> Result<(), DbError> {
    const MAX_RECORD_KEY_BYTES: usize = 1_048_576; // 1 MiB
    const MAX_RECORD_VAL_BYTES: usize = 67_108_864; // 64 MiB

    let mut header = [0u8; 9];
    loop {
        match reader.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(DbError::Backend(e.to_string())),
        }
        let op = header[0];
        let klen = u32::from_le_bytes(header[1..5].try_into().expect("4 bytes")) as usize;
        let vlen = u32::from_le_bytes(header[5..9].try_into().expect("4 bytes")) as usize;
        if klen > MAX_RECORD_KEY_BYTES || vlen > MAX_RECORD_VAL_BYTES {
            return Err(DbError::Backend(format!(
                "corrupted WAL/snapshot record size: key={klen}, val={vlen}"
            )));
        }
        let mut key = vec![0u8; klen];
        let mut val = vec![0u8; vlen];
        if reader.read_exact(&mut key).is_err() || reader.read_exact(&mut val).is_err() {
            // Ignore incomplete trailing record after an unclean shutdown.
            break;
        }
        match op {
            OP_PUT => {
                map.insert(key, val);
            }
            OP_DELETE => {
                map.remove(&key);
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
        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        write_record(&mut *wal, OP_PUT, key, value)?;
        wal.flush().map_err(|e| DbError::Backend(e.to_string()))?;
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        guard.insert(key.to_vec(), value.to_vec());
        Ok(())
    }

    fn delete(&self, key: &[u8]) -> Result<(), DbError> {
        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        write_record(&mut *wal, OP_DELETE, key, &[])?;
        wal.flush().map_err(|e| DbError::Backend(e.to_string()))?;
        let mut guard = self.entries.write().map_err(|_| DbError::LockPoisoned)?;
        guard.remove(key);
        Ok(())
    }

    fn write_batch(&self, batch: WriteBatch) -> Result<(), DbError> {
        let ops = batch.into_ops();
        let mut wal = self.wal.lock().map_err(|_| DbError::LockPoisoned)?;
        for op in &ops {
            match op {
                BatchOp::Put(k, v) => write_record(&mut *wal, OP_PUT, k, v)?,
                BatchOp::Delete(k) => write_record(&mut *wal, OP_DELETE, k, &[])?,
            }
        }
        wal.flush().map_err(|e| DbError::Backend(e.to_string()))?;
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
            .range(prefix.to_vec()..)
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
}
